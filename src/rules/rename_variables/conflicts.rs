//! Conflict proofs for targeted renames.
//!
//! A targeted rename is safe only when no occurrence can resolve to a
//! different binding after the rewrite. The checks here combine the lexical
//! scope tree with the enclosing function's control-flow graph: declarations
//! that cannot overlap in time do not conflict, while writes, reads and
//! captures that can execute under the new name still do. Anything the model
//! or graph cannot place falls back to the conservative lexical check.

use std::collections::{HashMap, HashSet};

use crate::cfg::analysis::{Liveness, Reachability};
use crate::cfg::{
    build_chunk, build_function, BlockId, ConditionKind, ControlFlowGraph, StatementOrigin,
    Terminator,
};
use crate::nodes::{
    Block, ChildVisitor, Expression, FunctionCall, FunctionExpression, FunctionStatement,
    Identifier, LastStatement, Prefix, ReadOnlyChildren, Statement, Variable, VariableAssignment,
};
use crate::process::{ImmutableProcessor, ImmutableVisitor, Walk};
use crate::semantic::{ScopeId, SemanticModel, SymbolId, SymbolKind};

use super::globals::ENVIRONMENT_NAME;

/// Returns whether renaming `symbol` to `new_name` would change the binding of
/// an occurrence.
pub(super) fn rename_would_conflict(
    block: &Block,
    model: &SemanticModel,
    symbol: SymbolId,
    new_name: &str,
) -> bool {
    let Some(symbol_info) = model.try_symbol(symbol) else {
        return true;
    };
    let declaring = symbol_info.declaring_scope;
    let symbol_order = scope_order(model, declaring, symbol);

    let targets: Vec<SymbolId> = model
        .symbols
        .iter()
        .filter(|candidate| {
            candidate.id != symbol
                && candidate.kind != SymbolKind::Global
                && candidate.name == new_name
        })
        .map(|candidate| candidate.id)
        .collect();
    let globals: Vec<SymbolId> = model
        .symbols
        .iter()
        .filter(|candidate| {
            candidate.id != symbol
                && candidate.kind == SymbolKind::Global
                && candidate.name == new_name
        })
        .map(|candidate| candidate.id)
        .collect();

    if targets.is_empty() && globals.is_empty() {
        return false;
    }

    // A synthesized binding has no declaration that can be renamed. Renaming
    // another occurrence onto its name would still change which implicit
    // receiver or global it denotes, so keep the conservative fallback.
    if targets
        .iter()
        .any(|target| model.symbol(*target).is_implicit())
    {
        return lexical_conflict(model, symbol, new_name);
    }

    let Some(function_scope) = model.function_scope_of(declaring) else {
        return lexical_conflict(model, symbol, new_name);
    };

    let body = if function_scope == model.chunk_scope() {
        block.clone()
    } else {
        let Some(body) = find_function_block(block, model, function_scope) else {
            return lexical_conflict(model, symbol, new_name);
        };
        body
    };
    let cfg = if function_scope == model.chunk_scope() {
        build_chunk(&body, model)
    } else {
        build_function(&body, model, function_scope)
    };
    let Ok(cfg) = cfg else {
        return lexical_conflict(model, symbol, new_name);
    };
    let Ok(liveness) = Liveness::analyze(&cfg, model) else {
        return lexical_conflict(model, symbol, new_name);
    };
    let Some(metadata) = ScopeMetadata::collect(&body, model) else {
        return lexical_conflict(model, symbol, new_name);
    };
    let reachability = Reachability::analyze(&cfg);
    let context = FunctionContext {
        cfg: &cfg,
        liveness: &liveness,
        metadata: &metadata,
        reachability: &reachability,
        function_scope,
    };

    let mut closure_facts: Option<ClosureFacts> = None;
    let mut closure_facts_failed = false;

    for target in targets {
        let target_info = model.symbol(target);
        let target_scope = target_info.declaring_scope;
        if model.function_scope_of(target_scope) != Some(function_scope) {
            // A declaration in another function region needs a proof spanning
            // both graphs. The lexical check remains the safe answer there.
            return lexical_conflict(model, symbol, new_name);
        }

        let relation = if target_scope == declaring {
            let order = scope_order(model, declaring, target);
            context.same_scope_conflict(model, symbol, target, symbol_order, order)
        } else if scope_is_within(declaring, target_scope, model) {
            context.inner_symbol_outer_target(model, symbol, target)
        } else if scope_is_within(target_scope, declaring, model) {
            context.outer_symbol_inner_target(model, symbol, target)
        } else {
            Some(false)
        };

        let Some(conflict) = relation else {
            return lexical_conflict(model, symbol, new_name);
        };
        if conflict {
            return true;
        }

        let target_is_later = if target_scope == declaring {
            symbol_order
                .zip(scope_order(model, declaring, target))
                .is_some_and(|(symbol_order, target_order)| symbol_order < target_order)
        } else {
            // An inner declaration is always introduced after the outer
            // binding that its block can see.
            scope_is_within(target_scope, declaring, model)
        };
        let target_is_earlier = if target_scope == declaring {
            symbol_order
                .zip(scope_order(model, declaring, target))
                .is_some_and(|(symbol_order, target_order)| target_order < symbol_order)
        } else {
            scope_is_within(declaring, target_scope, model)
        };

        let symbol_capture_needed = symbol_info.is_captured()
            && target_is_later
            && context.declaration_site(model, target, true).is_some();
        let target_capture_needed = target_info.is_captured() && target_is_earlier;
        if !symbol_capture_needed && !target_capture_needed {
            continue;
        }

        if closure_facts.is_none() && !closure_facts_failed {
            match ClosureFacts::collect(&body, model) {
                Some(facts) => closure_facts = Some(facts),
                None => closure_facts_failed = true,
            }
        }
        if closure_facts_failed {
            return lexical_conflict(model, symbol, new_name);
        }
        let facts = closure_facts
            .as_ref()
            .expect("closure facts were collected above");

        if symbol_capture_needed {
            match context.captured_conflict(model, facts, symbol, target) {
                Some(true) => return true,
                Some(false) => {}
                None => return lexical_conflict(model, symbol, new_name),
            }
        }
        if target_capture_needed {
            let Some(symbol_site) = context.declaration_site(model, symbol, true) else {
                continue;
            };
            match context.captured_target_conflict(model, facts, target, symbol_site, declaring) {
                Some(true) => return true,
                Some(false) => {}
                None => return lexical_conflict(model, symbol, new_name),
            }
        }
    }

    for global in globals {
        let conflict = match context.global_conflict(model, symbol, global) {
            Some(conflict) => conflict,
            None => return lexical_conflict(model, symbol, new_name),
        };
        if conflict {
            return true;
        }
    }

    false
}

fn scope_order(model: &SemanticModel, scope: ScopeId, symbol: SymbolId) -> Option<usize> {
    model
        .scope(scope)
        .symbols
        .iter()
        .position(|candidate| *candidate == symbol)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct Point {
    block: BlockId,
    index: usize,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum SiteKind {
    Local,
    Parameter,
    Iteration,
}

#[derive(Copy, Clone, Debug)]
struct DeclarationSite {
    kind: SiteKind,
    block: BlockId,
    index: usize,
    origin: Option<StatementOrigin>,
    body_start: Point,
}

impl DeclarationSite {
    fn after(self) -> Point {
        match self.kind {
            SiteKind::Local => Point {
                block: self.block,
                index: self.index + 1,
            },
            SiteKind::Parameter | SiteKind::Iteration => self.body_start,
        }
    }

    fn stop(self) -> Option<Point> {
        match self.kind {
            SiteKind::Local => Some(Point {
                block: self.block,
                index: self.index,
            }),
            SiteKind::Parameter => None,
            SiteKind::Iteration => Some(Point {
                block: self.block,
                index: self.index,
            }),
        }
    }
}

fn block_reenters_stop(start: Point, stops: &[Point]) -> bool {
    stops
        .iter()
        .any(|stop| stop.block == start.block && stop.index > start.index)
}

struct FunctionContext<'a> {
    cfg: &'a ControlFlowGraph,
    liveness: &'a Liveness,
    metadata: &'a ScopeMetadata,
    reachability: &'a Reachability,
    function_scope: ScopeId,
}

impl FunctionContext<'_> {
    fn same_scope_conflict(
        &self,
        model: &SemanticModel,
        symbol: SymbolId,
        target: SymbolId,
        symbol_order: Option<usize>,
        target_order: Option<usize>,
    ) -> Option<bool> {
        let symbol_site = self.declaration_site(model, symbol, false)?;
        let target_site = self.declaration_site(model, target, false)?;

        if simultaneously_bound(symbol_site, target_site) {
            return Some(true);
        }

        let symbol_order = symbol_order?;
        let target_order = target_order?;
        if symbol_order == target_order {
            return Some(true);
        }

        let symbol_site = self.declaration_site(model, symbol, true);
        let target_site = self.declaration_site(model, target, true);
        let (Some(symbol_site), Some(target_site)) = (symbol_site, target_site) else {
            return Some(false);
        };

        let (earlier, later) = if symbol_order < target_order {
            (symbol, target_site)
        } else {
            (target, symbol_site)
        };

        if later.kind != SiteKind::Local {
            return None;
        }
        if self
            .liveness
            .is_live_after_statement(later.block, later.index, earlier)
        {
            return Some(true);
        }

        Some(self.writes_reachable_after(model, later, earlier))
    }

    fn declaration_site(
        &self,
        model: &SemanticModel,
        symbol: SymbolId,
        reachable_only: bool,
    ) -> Option<DeclarationSite> {
        let info = model.try_symbol(symbol)?;
        match info.kind {
            SymbolKind::Global => None,
            SymbolKind::Parameter => Some(DeclarationSite {
                kind: SiteKind::Parameter,
                block: self.cfg.entry,
                index: 0,
                origin: None,
                body_start: Point {
                    block: self.cfg.entry,
                    index: 0,
                },
            }),
            SymbolKind::Iteration => {
                for block in self.cfg.iter_block_ids() {
                    if reachable_only && !self.reachability.is_reachable(block) {
                        continue;
                    }
                    let Terminator::ForLoop { defines, body, .. } = self.cfg.terminator(block)
                    else {
                        continue;
                    };
                    if defines.contains(&symbol) {
                        return Some(DeclarationSite {
                            kind: SiteKind::Iteration,
                            block,
                            index: self.cfg.block(block).statements.len(),
                            origin: None,
                            body_start: Point {
                                block: *body,
                                index: 0,
                            },
                        });
                    }
                }
                None
            }
            SymbolKind::Local => {
                for block in self.cfg.iter_block_ids() {
                    if reachable_only && !self.reachability.is_reachable(block) {
                        continue;
                    }
                    let basic = self.cfg.block(block);
                    for (index, statement) in basic.statements.iter().enumerate() {
                        if declares(statement, model, symbol) {
                            return Some(DeclarationSite {
                                kind: SiteKind::Local,
                                block,
                                index,
                                origin: basic.statement_origin(index),
                                body_start: Point {
                                    block,
                                    index: index + 1,
                                },
                            });
                        }
                    }
                }
                None
            }
        }
    }

    fn writes_reachable_after(
        &self,
        model: &SemanticModel,
        boundary: DeclarationSite,
        earlier: SymbolId,
    ) -> bool {
        let Some(earlier_site) = self.declaration_site(model, earlier, false) else {
            // Without a known declaration point the proof cannot exclude a
            // reachable write.
            return true;
        };
        let mut stops = Vec::new();
        if let Some(stop) = boundary.stop() {
            stops.push(stop);
        }
        if let Some(stop) = earlier_site.stop() {
            if !stops.contains(&stop) {
                stops.push(stop);
            }
        }
        let mut visited = HashSet::new();
        self.writes_after_inner(
            boundary.after(),
            &stops,
            earlier_site,
            earlier,
            &mut visited,
        )
    }

    fn writes_after_inner(
        &self,
        start: Point,
        stops: &[Point],
        earlier_site: DeclarationSite,
        earlier: SymbolId,
        visited: &mut HashSet<Point>,
    ) -> bool {
        if !visited.insert(start) {
            return false;
        }
        if block_reenters_stop(start, stops) {
            return false;
        }
        let statement_count = self.cfg.block(start.block).statements.len();
        let definitions = &self.liveness.statement_defs[start.block.index()];
        for (offset, statement) in definitions[start.index..statement_count].iter().enumerate() {
            let index = start.index + offset;
            let point = Point {
                block: start.block,
                index,
            };
            if stops.contains(&point) {
                return false;
            }
            if statement[earlier.index()] {
                return true;
            }
        }

        if earlier_site.kind == SiteKind::Iteration
            && earlier_site.block == start.block
            && earlier_site.index == statement_count
        {
            return false;
        }
        if let Terminator::ForLoop { defines, .. } = self.cfg.terminator(start.block) {
            if defines.contains(&earlier) {
                return false;
            }
        }

        for &successor in self.cfg.successors(start.block) {
            if self.writes_after_inner(
                Point {
                    block: successor,
                    index: 0,
                },
                stops,
                earlier_site,
                earlier,
                visited,
            ) {
                return true;
            }
        }
        false
    }

    fn outer_symbol_inner_target(
        &self,
        model: &SemanticModel,
        symbol: SymbolId,
        target: SymbolId,
    ) -> Option<bool> {
        self.declaration_site(model, target, false)?;
        let Some(target_site) = self.declaration_site(model, target, true) else {
            // A declaration that cannot execute never shadows the outer
            // binding.
            return Some(false);
        };
        self.uses_after_in_scope(
            model,
            target_site,
            symbol,
            model.symbol(target).declaring_scope,
        )
    }

    fn inner_symbol_outer_target(
        &self,
        model: &SemanticModel,
        symbol: SymbolId,
        target: SymbolId,
    ) -> Option<bool> {
        self.declaration_site(model, symbol, false)?;
        let Some(symbol_site) = self.declaration_site(model, symbol, true) else {
            return Some(false);
        };
        self.uses_after_in_scope(
            model,
            symbol_site,
            target,
            model.symbol(symbol).declaring_scope,
        )
    }

    fn uses_after_in_scope(
        &self,
        model: &SemanticModel,
        boundary: DeclarationSite,
        use_symbol: SymbolId,
        shadow_scope: ScopeId,
    ) -> Option<bool> {
        let mut stops = Vec::new();
        if let Some(stop) = boundary.stop() {
            stops.push(stop);
        }
        let mut visited = HashSet::new();
        self.uses_after_in_scope_inner(
            model,
            boundary.after(),
            use_symbol,
            shadow_scope,
            &stops,
            &mut visited,
        )
    }

    fn uses_after_in_scope_inner(
        &self,
        model: &SemanticModel,
        start: Point,
        use_symbol: SymbolId,
        shadow_scope: ScopeId,
        stops: &[Point],
        visited: &mut HashSet<Point>,
    ) -> Option<bool> {
        if !visited.insert(start) {
            return Some(false);
        }
        if block_reenters_stop(start, stops) {
            return Some(false);
        }
        let basic = self.cfg.block(start.block);
        let statement_count = basic.statements.len();
        for index in start.index..statement_count {
            let point = Point {
                block: start.block,
                index,
            };
            if stops.contains(&point) {
                return Some(false);
            }
            let origin = basic.statement_origin(index)?;
            let scope = self.metadata.scope_of(origin)?;
            if !scope_is_within(scope, shadow_scope, model) {
                return Some(false);
            }
            if self.liveness.statement_uses[start.block.index()][index][use_symbol.index()]
                || self.liveness.statement_defs[start.block.index()][index][use_symbol.index()]
            {
                return Some(true);
            }
        }

        if let Some(scope) = self.metadata.terminator_scope(self.cfg, start.block) {
            if !scope_is_within(scope, shadow_scope, model) {
                return Some(false);
            }
            if self.liveness.terminator_uses[start.block.index()][use_symbol.index()] {
                return Some(true);
            }
        } else if self.liveness.terminator_uses[start.block.index()][use_symbol.index()] {
            return None;
        }

        for &successor in self.cfg.successors(start.block) {
            if self.uses_after_in_scope_inner(
                model,
                Point {
                    block: successor,
                    index: 0,
                },
                use_symbol,
                shadow_scope,
                stops,
                visited,
            )? {
                return Some(true);
            }
        }
        Some(false)
    }

    fn global_conflict(
        &self,
        model: &SemanticModel,
        symbol: SymbolId,
        global: SymbolId,
    ) -> Option<bool> {
        self.declaration_site(model, symbol, false)?;
        let Some(site) = self.declaration_site(model, symbol, true) else {
            return Some(false);
        };
        let declaring = model.symbol(symbol).declaring_scope;
        let function_scope = self.function_scope;

        for usage in model.try_uses_of(global).unwrap_or(&[]) {
            if !scope_is_within(usage.scope, declaring, model) {
                continue;
            }
            // Code in a nested function can run after the local declaration
            // even when the closure was created earlier. Keep the conservative
            // conflict for every global use reached through a function
            // boundary.
            if model.function_scope_of(usage.scope) != Some(function_scope) {
                return Some(true);
            }
        }

        self.uses_after_in_scope(model, site, global, declaring)
    }

    fn captured_conflict(
        &self,
        model: &SemanticModel,
        facts: &ClosureFacts,
        symbol: SymbolId,
        target: SymbolId,
    ) -> Option<bool> {
        let target_site = self.declaration_site(model, target, true)?;
        let shadow_scope = model.symbol(target).declaring_scope;

        let mut roots = HashSet::new();
        let mut strict = HashSet::new();
        for scope in &model.symbol(symbol).capturing_scopes {
            let index = facts.closure_by_scope(*scope)?;
            let root = facts.root(index)?;
            roots.insert(root);
            facts.collect_ancestors(index, &mut strict)?;
        }

        if roots.is_empty() {
            return None;
        }

        let mut required = roots.clone();
        let mut queue: Vec<usize> = roots.iter().copied().collect();
        while let Some(index) = queue.pop() {
            for scope in facts.capturing_scopes_of_binding(model, index) {
                let capturing = facts.closure_by_scope(scope)?;
                let root = facts.root(capturing)?;
                facts.collect_ancestors(capturing, &mut strict)?;
                if required.insert(root) {
                    queue.push(root);
                }
            }
        }

        let mut relevant = HashSet::new();
        let mut creation_points = HashMap::new();
        let mut call_points = HashMap::new();
        for &root in &required {
            let record = facts.record(root)?;
            let creation_scope = self.metadata.scope_of(record.creation)?;
            if scope_is_within(creation_scope, shadow_scope, model) {
                relevant.insert(root);
                creation_points.insert(root, self.metadata.point_of(self.cfg, record.creation)?);
            }
            let mut calls = Vec::new();
            for call in facts.calls_of(root) {
                if model.function_scope_of(call.scope) != Some(self.function_scope) {
                    continue;
                }
                if scope_is_within(call.scope, shadow_scope, model) {
                    calls.push(self.metadata.point_of(self.cfg, call.origin)?);
                }
            }
            if !calls.is_empty() {
                relevant.insert(root);
                call_points.insert(root, calls);
            }
        }

        if relevant.is_empty() {
            return Some(false);
        }
        for &index in &strict {
            if relevant.contains(&facts.root(index)?) && !facts.confined(model, index) {
                return Some(true);
            }
        }

        for root in relevant {
            if let Some(creation) = creation_points.get(&root) {
                let record = facts.record(root)?;
                if target_site.origin == Some(record.creation) {
                    return Some(true);
                }
                if self.reachable_after(target_site, *creation) {
                    return Some(true);
                }
            }
            if let Some(calls) = call_points.get(&root) {
                for call in calls {
                    if self.reachable_after(target_site, *call) {
                        return Some(true);
                    }
                }
            }
        }

        Some(false)
    }

    fn captured_target_conflict(
        &self,
        model: &SemanticModel,
        facts: &ClosureFacts,
        target: SymbolId,
        symbol_site: DeclarationSite,
        shadow_scope: ScopeId,
    ) -> Option<bool> {
        for scope in &model.symbol(target).capturing_scopes {
            let capturing = facts.closure_by_scope(*scope)?;
            let root = facts.root(capturing)?;
            let record = facts.record(root)?;
            let creation_scope = self.metadata.scope_of(record.creation)?;
            if !scope_is_within(creation_scope, shadow_scope, model) {
                continue;
            }
            let creation = self.metadata.point_of(self.cfg, record.creation)?;
            if self.reachable_after(symbol_site, creation) {
                return Some(true);
            }
        }
        Some(false)
    }

    fn reachable_after(&self, boundary: DeclarationSite, goal: Point) -> bool {
        let mut stops = Vec::new();
        if let Some(stop) = boundary.stop() {
            stops.push(stop);
        }
        let mut visited = HashSet::new();
        self.reachable_after_inner(boundary.after(), goal, &stops, &mut visited)
    }

    fn reachable_after_inner(
        &self,
        start: Point,
        goal: Point,
        stops: &[Point],
        visited: &mut HashSet<Point>,
    ) -> bool {
        if !visited.insert(start) {
            return false;
        }
        if block_reenters_stop(start, stops) {
            return false;
        }
        if start == goal {
            return true;
        }
        let statement_count = self.cfg.block(start.block).statements.len();
        let mut index = start.index;
        while index < statement_count {
            let point = Point {
                block: start.block,
                index,
            };
            if stops.contains(&point) {
                return false;
            }
            if point == goal {
                return true;
            }
            index += 1;
        }
        if goal.block == start.block && goal.index == index {
            return true;
        }
        for &successor in self.cfg.successors(start.block) {
            if self.reachable_after_inner(
                Point {
                    block: successor,
                    index: 0,
                },
                goal,
                stops,
                visited,
            ) {
                return true;
            }
        }
        false
    }
}

fn simultaneously_bound(symbol: DeclarationSite, target: DeclarationSite) -> bool {
    match (symbol.kind, target.kind) {
        (SiteKind::Parameter, SiteKind::Parameter) => true,
        (SiteKind::Iteration, SiteKind::Iteration) => true,
        (SiteKind::Local, SiteKind::Local) => {
            symbol.block == target.block && symbol.index == target.index
        }
        _ => false,
    }
}

fn declares(statement: &Statement, model: &SemanticModel, symbol: SymbolId) -> bool {
    match statement {
        Statement::LocalAssign(assignment) => assignment
            .iter_variables()
            .any(|variable| model.resolve_identifier(variable.get_identifier()) == Some(symbol)),
        Statement::LocalFunction(function) => {
            model.resolve_identifier(function.get_identifier()) == Some(symbol)
        }
        _ => false,
    }
}

fn scope_is_within(scope: ScopeId, ancestor: ScopeId, model: &SemanticModel) -> bool {
    let mut current = Some(scope);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        current = model.scope(id).parent;
    }
    false
}

fn lexical_conflict(model: &SemanticModel, symbol: SymbolId, new_name: &str) -> bool {
    let declaring = model.symbol(symbol).declaring_scope;
    let mut visible = vec![declaring];
    let mut index = 0;
    while index < visible.len() {
        let scope = visible[index];
        visible.extend(model.scope(scope).children.iter().copied());
        index += 1;
    }
    let mut ancestor = model.scope(declaring).parent;
    while let Some(scope) = ancestor {
        visible.push(scope);
        ancestor = model.scope(scope).parent;
    }
    for scope in &visible {
        for &other in &model.scope(*scope).symbols {
            if other != symbol && model.symbol(other).name == new_name {
                return true;
            }
        }
    }
    model.symbols.iter().any(|candidate| {
        candidate.kind == SymbolKind::Global
            && candidate.name == new_name
            && candidate.id != symbol
            && candidate.name != ENVIRONMENT_NAME
    })
}

fn find_function_block(block: &Block, model: &SemanticModel, target: ScopeId) -> Option<Block> {
    struct Finder<'a> {
        model: &'a SemanticModel,
        target: ScopeId,
        found: Option<Block>,
    }

    impl ImmutableProcessor for Finder<'_> {
        fn process_block(&mut self, block: &Block) {
            if self.found.is_none() && self.model.try_scope_of(block).ok() == Some(self.target) {
                self.found = Some(block.clone());
            }
        }
    }

    let mut finder = Finder {
        model,
        target,
        found: None,
    };
    Walk::visit_block(block, &mut finder);
    finder.found
}

struct ScopeMetadata {
    origin_scope: HashMap<StatementOrigin, ScopeId>,
    repeat_condition_scope: HashMap<StatementOrigin, ScopeId>,
}

impl ScopeMetadata {
    fn collect(block: &Block, model: &SemanticModel) -> Option<Self> {
        let mut metadata = Self {
            origin_scope: HashMap::new(),
            repeat_condition_scope: HashMap::new(),
        };
        metadata.collect_block(block, model)?;
        Some(metadata)
    }

    fn collect_block(&mut self, block: &Block, model: &SemanticModel) -> Option<()> {
        let identity = block.get_identity()?;
        let scope = model.try_scope_of(block).ok()?;
        for (index, statement) in block.iter_statements().enumerate() {
            let origin = StatementOrigin {
                block: identity,
                index: index as u32,
            };
            self.origin_scope.insert(origin, scope);
            match statement {
                Statement::Do(statement) => self.collect_block(statement.get_block(), model)?,
                Statement::GenericFor(statement) => {
                    self.collect_block(statement.get_block(), model)?;
                }
                Statement::If(statement) => {
                    for branch in statement.iter_branches() {
                        self.collect_block(branch.get_block(), model)?;
                    }
                    if let Some(block) = statement.get_else_block() {
                        self.collect_block(block, model)?;
                    }
                }
                Statement::NumericFor(statement) => {
                    self.collect_block(statement.get_block(), model)?;
                }
                Statement::Repeat(statement) => {
                    let body_scope = model.try_scope_of(statement.get_block()).ok()?;
                    self.repeat_condition_scope.insert(origin, body_scope);
                    self.collect_block(statement.get_block(), model)?;
                }
                Statement::While(statement) => {
                    self.collect_block(statement.get_block(), model)?;
                }
                Statement::Assign(_)
                | Statement::Call(_)
                | Statement::CompoundAssign(_)
                | Statement::Function(_)
                | Statement::Goto(_)
                | Statement::Label(_)
                | Statement::LocalAssign(_)
                | Statement::LocalFunction(_)
                | Statement::TypeDeclaration(_)
                | Statement::TypeFunction(_) => {}
            }
        }
        let last_origin = StatementOrigin {
            block: identity,
            index: block.statements_len() as u32,
        };
        self.origin_scope.insert(last_origin, scope);
        Some(())
    }

    fn scope_of(&self, origin: StatementOrigin) -> Option<ScopeId> {
        self.origin_scope.get(&origin).copied()
    }

    fn point_of(&self, cfg: &ControlFlowGraph, origin: StatementOrigin) -> Option<Point> {
        for block in cfg.iter_block_ids() {
            let basic = cfg.block(block);
            for (index, recorded) in basic.statement_origins.iter().enumerate() {
                if *recorded == origin {
                    return Some(Point { block, index });
                }
            }
            let tail = Point {
                block,
                index: basic.statements.len(),
            };
            if basic.branch_origin.is_some_and(|branch| {
                StatementOrigin {
                    block: branch.block,
                    index: branch.statement,
                } == origin
            }) || basic.terminator_origin == Some(origin)
            {
                return Some(tail);
            }
            if !basic.expressions.is_empty() {
                let successor = *basic.successors.first()?;
                if cfg.loop_headers.get(&origin) == Some(&successor) {
                    return Some(tail);
                }
            }
        }
        None
    }

    fn terminator_scope(&self, cfg: &ControlFlowGraph, block: BlockId) -> Option<ScopeId> {
        let basic = cfg.block(block);
        if let Some(origin) = basic.branch_origin {
            let owner = StatementOrigin {
                block: origin.block,
                index: origin.statement,
            };
            if origin.kind == ConditionKind::Repeat {
                return self.repeat_condition_scope.get(&owner).copied();
            }
            return self.scope_of(owner);
        }
        if !basic.expressions.is_empty() {
            let successor = *basic.successors.first()?;
            let mut headers = cfg
                .loop_headers
                .iter()
                .filter(|(_, header)| **header == successor)
                .map(|(origin, _)| *origin)
                .collect::<Vec<_>>();
            headers.sort();
            return headers.first().and_then(|origin| self.scope_of(*origin));
        }
        basic
            .terminator_origin
            .and_then(|origin| self.scope_of(origin))
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ClosureKind {
    Binding(SymbolId),
    Iife,
    Unconfined,
}

struct ClosureRecord {
    parent: Option<usize>,
    kind: ClosureKind,
    creation: StatementOrigin,
}

#[derive(Copy, Clone, Debug)]
struct CallSite {
    origin: StatementOrigin,
    scope: ScopeId,
}

#[derive(Default)]
struct BindingUsage {
    calls: Vec<CallSite>,
    alias_reads: usize,
    alias_writes: usize,
}

struct AliasEdge {
    source: SymbolId,
    target: SymbolId,
    declaration: bool,
}

struct ClosureFacts {
    closures: Vec<ClosureRecord>,
    scopes: HashMap<ScopeId, usize>,
    bindings: HashMap<SymbolId, BindingUsage>,
    aliases: Vec<AliasEdge>,
}

impl ClosureFacts {
    fn collect(block: &Block, model: &SemanticModel) -> Option<Self> {
        let mut collector = ClosureCollector {
            model,
            closures: Vec::new(),
            scopes: HashMap::new(),
            bindings: HashMap::new(),
            aliases: Vec::new(),
            current: None,
            current_scope: None,
        };
        collector.walk_block(block)?;
        Some(Self {
            closures: collector.closures,
            scopes: collector.scopes,
            bindings: collector.bindings,
            aliases: collector.aliases,
        })
    }

    fn closure_by_scope(&self, scope: ScopeId) -> Option<usize> {
        self.scopes.get(&scope).copied()
    }

    fn record(&self, index: usize) -> Option<&ClosureRecord> {
        self.closures.get(index)
    }

    fn root(&self, mut index: usize) -> Option<usize> {
        for _ in 0..self.closures.len() {
            let parent = self.closures.get(index)?.parent;
            match parent {
                Some(parent) => index = parent,
                None => return Some(index),
            }
        }
        None
    }

    fn collect_ancestors(&self, mut index: usize, chain: &mut HashSet<usize>) -> Option<()> {
        for _ in 0..self.closures.len() {
            if !chain.insert(index) {
                return Some(());
            }
            let parent = self.closures.get(index)?.parent;
            match parent {
                Some(parent) => index = parent,
                None => return Some(()),
            }
        }
        None
    }

    fn calls_of(&self, index: usize) -> Vec<CallSite> {
        let mut calls = Vec::new();
        let mut seen = HashSet::new();
        self.collect_calls(index, &mut calls, &mut seen);
        calls
    }

    fn collect_calls(&self, index: usize, calls: &mut Vec<CallSite>, seen: &mut HashSet<SymbolId>) {
        let Some(record) = self.record(index) else {
            return;
        };
        let ClosureKind::Binding(binding) = record.kind else {
            return;
        };
        let mut symbols = vec![binding];
        let mut cursor = 0;
        while cursor < symbols.len() {
            let symbol = symbols[cursor];
            cursor += 1;
            if !seen.insert(symbol) {
                continue;
            }
            if let Some(usage) = self.bindings.get(&symbol) {
                calls.extend(usage.calls.iter().copied());
            }
            for alias in &self.aliases {
                if alias.source == symbol && !symbols.contains(&alias.target) {
                    symbols.push(alias.target);
                }
            }
        }
    }

    fn confined(&self, model: &SemanticModel, index: usize) -> bool {
        let mut visiting = HashSet::new();
        self.confined_inner(model, index, &mut visiting)
    }

    fn confined_inner(
        &self,
        model: &SemanticModel,
        index: usize,
        visiting: &mut HashSet<usize>,
    ) -> bool {
        if !visiting.insert(index) {
            return false;
        }
        let Some(record) = self.record(index) else {
            return false;
        };
        let result = match record.kind {
            ClosureKind::Iife => true,
            ClosureKind::Unconfined => false,
            ClosureKind::Binding(binding) => self.binding_confined(model, binding, visiting),
        };
        visiting.remove(&index);
        result
    }

    fn binding_confined(
        &self,
        model: &SemanticModel,
        binding: SymbolId,
        visiting: &mut HashSet<usize>,
    ) -> bool {
        let Some(info) = model.try_symbol(binding) else {
            return false;
        };
        if info.kind == SymbolKind::Global || info.is_implicit() {
            return false;
        }

        let mut symbols = vec![binding];
        let mut cursor = 0;
        let mut seen = HashSet::new();
        while cursor < symbols.len() {
            let symbol = symbols[cursor];
            cursor += 1;
            if !seen.insert(symbol) {
                continue;
            }
            let Some(info) = model.try_symbol(symbol) else {
                return false;
            };
            if info.kind == SymbolKind::Global || info.is_implicit() {
                return false;
            }
            let Some(usage) = self.bindings.get(&symbol) else {
                // A closure binding is created below, even if it is never
                // called. Missing use bookkeeping is still a failed proof.
                return false;
            };
            let alias_reads: usize = self
                .aliases
                .iter()
                .filter(|alias| alias.source == symbol)
                .count();
            let alias_writes: usize = self
                .aliases
                .iter()
                .filter(|alias| alias.target == symbol && !alias.declaration)
                .count();
            if usage.alias_reads != alias_reads || usage.alias_writes != alias_writes {
                return false;
            }
            let expected_writes = 1 + alias_writes;
            if info.read_count != usage.calls.len() + alias_reads
                || info.write_count != expected_writes
            {
                return false;
            }
            for alias in &self.aliases {
                if alias.source == symbol && !symbols.contains(&alias.target) {
                    symbols.push(alias.target);
                }
            }
        }

        for &symbol in &symbols {
            for scope in &model.symbol(symbol).capturing_scopes {
                let Some(capturing) = self.closure_by_scope(*scope) else {
                    return false;
                };
                // Recursive and mutually recursive helpers are already being
                // proved; every one of their uses still has to pass the direct
                // call/alias accounting above.
                if visiting.contains(&capturing) {
                    continue;
                }
                if !self.confined_inner(model, capturing, visiting) {
                    return false;
                }
            }
        }
        true
    }

    fn capturing_scopes_of_binding(&self, model: &SemanticModel, index: usize) -> Vec<ScopeId> {
        let Some(record) = self.record(index) else {
            return Vec::new();
        };
        let ClosureKind::Binding(binding) = record.kind else {
            return Vec::new();
        };
        let mut scopes = Vec::new();
        let mut symbols = vec![binding];
        let mut cursor = 0;
        let mut seen = HashSet::new();
        while cursor < symbols.len() {
            let symbol = symbols[cursor];
            cursor += 1;
            if !seen.insert(symbol) {
                continue;
            }
            scopes.extend(model.symbol(symbol).capturing_scopes.iter().copied());
            for alias in &self.aliases {
                if alias.source == symbol && !symbols.contains(&alias.target) {
                    symbols.push(alias.target);
                }
            }
        }
        scopes
    }
}

struct ClosureCollector<'a> {
    model: &'a SemanticModel,
    closures: Vec<ClosureRecord>,
    scopes: HashMap<ScopeId, usize>,
    bindings: HashMap<SymbolId, BindingUsage>,
    aliases: Vec<AliasEdge>,
    current: Option<usize>,
    current_scope: Option<ScopeId>,
}

impl<'a> ClosureCollector<'a> {
    fn walk_block(&mut self, block: &Block) -> Option<()> {
        let identity = block.get_identity()?;
        let scope = self.model.try_scope_of(block).ok()?;
        let previous = self.current_scope.replace(scope);
        let result = (|| {
            for (index, statement) in block.iter_statements().enumerate() {
                let origin = StatementOrigin {
                    block: identity,
                    index: index as u32,
                };
                self.walk_statement(statement, origin)?;
            }
            if let Some(last) = block.get_last_statement() {
                self.walk_last_statement(
                    last,
                    StatementOrigin {
                        block: identity,
                        index: block.statements_len() as u32,
                    },
                )?;
            }
            Some(())
        })();
        self.current_scope = previous;
        result
    }

    fn walk_statement(&mut self, statement: &Statement, origin: StatementOrigin) -> Option<()> {
        match statement {
            Statement::LocalFunction(function) => {
                let binding = self.model.resolve_identifier(function.get_identifier())?;
                let index =
                    self.push_closure(function.get_block(), origin, ClosureKind::Binding(binding))?;
                self.bindings.entry(binding).or_default();
                self.walk_closure_body(index, function.get_block())
            }
            Statement::Function(function) => {
                let binding = simple_function_binding(function, self.model);
                let kind = binding.map_or(ClosureKind::Unconfined, ClosureKind::Binding);
                let index = self.push_closure(function.get_block(), origin, kind)?;
                if let Some(binding) = binding {
                    self.bindings.entry(binding).or_default();
                }
                self.walk_closure_body(index, function.get_block())
            }
            Statement::TypeFunction(function) => {
                let index =
                    self.push_closure(function.get_block(), origin, ClosureKind::Unconfined)?;
                self.walk_closure_body(index, function.get_block())
            }
            Statement::Do(statement) => self.walk_block(statement.get_block()),
            Statement::GenericFor(statement) => {
                for expression in statement.iter_expressions() {
                    self.walk_expression(expression, origin, ExpressionContext::Other)?;
                }
                self.walk_block(statement.get_block())
            }
            Statement::If(statement) => {
                for branch in statement.iter_branches() {
                    self.walk_expression(branch.get_condition(), origin, ExpressionContext::Other)?;
                    self.walk_block(branch.get_block())?;
                }
                if let Some(block) = statement.get_else_block() {
                    self.walk_block(block)?;
                }
                Some(())
            }
            Statement::NumericFor(statement) => {
                self.walk_expression(statement.get_start(), origin, ExpressionContext::Other)?;
                self.walk_expression(statement.get_end(), origin, ExpressionContext::Other)?;
                if let Some(step) = statement.get_step() {
                    self.walk_expression(step, origin, ExpressionContext::Other)?;
                }
                self.walk_block(statement.get_block())
            }
            Statement::Repeat(statement) => {
                self.walk_block(statement.get_block())?;
                self.walk_expression(statement.get_condition(), origin, ExpressionContext::Other)
            }
            Statement::While(statement) => {
                self.walk_expression(statement.get_condition(), origin, ExpressionContext::Other)?;
                self.walk_block(statement.get_block())
            }
            Statement::Assign(statement) => {
                let binding = simple_assignment_binding(statement, self.model);
                self.walk_assignment_values(
                    binding,
                    statement.iter_values(),
                    statement.values_len(),
                    origin,
                    false,
                )?;
                for variable in statement.iter_variables() {
                    self.walk_variable(variable, origin)?;
                }
                Some(())
            }
            Statement::Call(call) => self.walk_call(call, origin),
            Statement::CompoundAssign(statement) => {
                self.walk_variable(statement.get_variable(), origin)?;
                self.walk_expression(statement.get_value(), origin, ExpressionContext::Other)
            }
            Statement::LocalAssign(statement) => {
                let binding = simple_local_binding(statement, self.model);
                self.walk_assignment_values(
                    binding,
                    statement.iter_values(),
                    statement.values_len(),
                    origin,
                    true,
                )
            }
            Statement::Goto(_) | Statement::Label(_) | Statement::TypeDeclaration(_) => Some(()),
        }
    }

    fn walk_last_statement(
        &mut self,
        statement: &LastStatement,
        origin: StatementOrigin,
    ) -> Option<()> {
        if let LastStatement::Return(statement) = statement {
            for expression in statement.iter_expressions() {
                self.walk_expression(expression, origin, ExpressionContext::Other)?;
            }
        }
        Some(())
    }

    fn walk_assignment_values<'b>(
        &mut self,
        binding: Option<SymbolId>,
        values: impl Iterator<Item = &'b Expression>,
        values_len: usize,
        origin: StatementOrigin,
        declaration: bool,
    ) -> Option<()> {
        for (index, value) in values.enumerate() {
            if index == 0 && values_len == 1 {
                if let Some(target) = binding {
                    if function_expression(value).is_some() {
                        self.walk_expression(value, origin, ExpressionContext::Binding(target))?;
                        continue;
                    }
                    if let Some(source) = identifier_value(value, self.model) {
                        if source != target {
                            self.record_alias(source, target, declaration);
                            continue;
                        }
                    }
                }
            }
            self.walk_expression(value, origin, ExpressionContext::Other)?;
        }
        Some(())
    }

    fn push_closure(
        &mut self,
        body: &Block,
        origin: StatementOrigin,
        kind: ClosureKind,
    ) -> Option<usize> {
        let scope = self.model.try_scope_of(body).ok()?;
        if !self.model.scope(scope).kind.is_function_boundary() {
            return None;
        }
        let index = self.closures.len();
        let parent = self.current;
        self.closures.push(ClosureRecord {
            parent,
            kind,
            creation: origin,
        });
        self.scopes.insert(scope, index);
        Some(index)
    }

    fn walk_closure_body(&mut self, index: usize, body: &Block) -> Option<()> {
        let previous = self.current.replace(index);
        let result = self.walk_block(body);
        self.current = previous;
        result
    }

    fn walk_expression(
        &mut self,
        expression: &Expression,
        origin: StatementOrigin,
        context: ExpressionContext,
    ) -> Option<()> {
        match expression {
            Expression::Function(function) => {
                let index = self.push_closure(function.get_block(), origin, context.kind())?;
                if let ExpressionContext::Binding(binding) = context {
                    self.bindings.entry(binding).or_default();
                }
                self.walk_closure_body(index, function.get_block())
            }
            Expression::Parenthese(parenthese) => {
                self.walk_expression(parenthese.inner_expression(), origin, context)
            }
            Expression::Call(call) => self.walk_call(call, origin),
            _ => {
                let mut visitor = ChildCollector {
                    collector: self,
                    origin,
                    error: false,
                };
                expression.for_each_child(&mut visitor);
                if visitor.error {
                    None
                } else {
                    Some(())
                }
            }
        }
    }

    fn walk_call(&mut self, call: &FunctionCall, origin: StatementOrigin) -> Option<()> {
        if !call.has_method() {
            if let Some(function) = iife_function(call.get_prefix()) {
                let index = self.push_closure(function.get_block(), origin, ClosureKind::Iife)?;
                self.walk_closure_body(index, function.get_block())?;
            } else if let Some(identifier) = direct_callee(call.get_prefix()) {
                if let Some(symbol) = self.model.resolve_identifier(identifier) {
                    let scope = self.current_scope?;
                    self.bindings
                        .entry(symbol)
                        .or_default()
                        .calls
                        .push(CallSite { origin, scope });
                }
            } else {
                self.walk_prefix(call.get_prefix(), origin)?;
            }
        } else {
            self.walk_prefix(call.get_prefix(), origin)?;
        }
        self.walk_arguments(call, origin)
    }

    fn walk_arguments(&mut self, call: &FunctionCall, origin: StatementOrigin) -> Option<()> {
        match call.get_arguments() {
            crate::nodes::Arguments::Tuple(tuple) => {
                for expression in tuple.iter_values() {
                    self.walk_expression(expression, origin, ExpressionContext::Other)?;
                }
            }
            crate::nodes::Arguments::String(_) => {}
            crate::nodes::Arguments::Table(table) => {
                self.walk_table(table, origin)?;
            }
        }
        Some(())
    }

    fn walk_table(
        &mut self,
        table: &crate::nodes::TableExpression,
        origin: StatementOrigin,
    ) -> Option<()> {
        let mut visitor = ChildCollector {
            collector: self,
            origin,
            error: false,
        };
        table.for_each_child(&mut visitor);
        if visitor.error {
            None
        } else {
            Some(())
        }
    }

    fn walk_prefix(&mut self, prefix: &Prefix, origin: StatementOrigin) -> Option<()> {
        match prefix {
            Prefix::Identifier(_) => Some(()),
            Prefix::Call(call) => self.walk_call(call, origin),
            Prefix::Field(field) => self.walk_prefix(field.get_prefix(), origin),
            Prefix::Index(index) => {
                self.walk_prefix(index.get_prefix(), origin)?;
                self.walk_expression(index.get_index(), origin, ExpressionContext::Other)
            }
            Prefix::Parenthese(parenthese) => self.walk_expression(
                parenthese.inner_expression(),
                origin,
                ExpressionContext::Other,
            ),
            Prefix::TypeInstantiation(instantiation) => {
                self.walk_prefix(instantiation.get_prefix(), origin)
            }
        }
    }

    fn walk_variable(&mut self, variable: &Variable, origin: StatementOrigin) -> Option<()> {
        match variable {
            Variable::Identifier(_) => Some(()),
            Variable::Field(field) => self.walk_prefix(field.get_prefix(), origin),
            Variable::Index(index) => {
                self.walk_prefix(index.get_prefix(), origin)?;
                self.walk_expression(index.get_index(), origin, ExpressionContext::Other)
            }
        }
    }

    fn record_alias(&mut self, source: SymbolId, target: SymbolId, declaration: bool) {
        self.bindings.entry(source).or_default().alias_reads += 1;
        if declaration {
            self.bindings.entry(target).or_default();
        } else {
            self.bindings.entry(target).or_default().alias_writes += 1;
        }
        self.aliases.push(AliasEdge {
            source,
            target,
            declaration,
        });
    }
}

struct ChildCollector<'a, 'b> {
    collector: &'a mut ClosureCollector<'b>,
    origin: StatementOrigin,
    error: bool,
}

impl ChildVisitor for ChildCollector<'_, '_> {
    fn expression(&mut self, expression: &Expression) {
        if self.error {
            return;
        }
        if self
            .collector
            .walk_expression(expression, self.origin, ExpressionContext::Other)
            .is_none()
        {
            self.error = true;
        }
    }

    fn prefix(&mut self, prefix: &Prefix) {
        if self.error {
            return;
        }
        if self.collector.walk_prefix(prefix, self.origin).is_none() {
            self.error = true;
        }
    }

    fn variable(&mut self, variable: &Variable) {
        if self.error {
            return;
        }
        if self
            .collector
            .walk_variable(variable, self.origin)
            .is_none()
        {
            self.error = true;
        }
    }

    fn arguments(&mut self, arguments: &crate::nodes::Arguments) {
        if self.error {
            return;
        }
        let mut visitor = ChildArguments {
            collector: self.collector,
            origin: self.origin,
            error: false,
        };
        arguments.for_each_child(&mut visitor);
        if visitor.error {
            self.error = true;
        }
    }

    fn table(&mut self, table: &crate::nodes::TableExpression) {
        if self.error {
            return;
        }
        if self.collector.walk_table(table, self.origin).is_none() {
            self.error = true;
        }
    }
}

struct ChildArguments<'a, 'b> {
    collector: &'a mut ClosureCollector<'b>,
    origin: StatementOrigin,
    error: bool,
}

impl ChildVisitor for ChildArguments<'_, '_> {
    fn expression(&mut self, expression: &Expression) {
        if self.error {
            return;
        }
        if self
            .collector
            .walk_expression(expression, self.origin, ExpressionContext::Other)
            .is_none()
        {
            self.error = true;
        }
    }

    fn table(&mut self, table: &crate::nodes::TableExpression) {
        if self.error {
            return;
        }
        if self.collector.walk_table(table, self.origin).is_none() {
            self.error = true;
        }
    }
}

#[derive(Copy, Clone)]
enum ExpressionContext {
    Other,
    Binding(SymbolId),
}

impl ExpressionContext {
    fn kind(self) -> ClosureKind {
        match self {
            ExpressionContext::Other => ClosureKind::Unconfined,
            ExpressionContext::Binding(symbol) => ClosureKind::Binding(symbol),
        }
    }
}

fn simple_local_binding(statement: &VariableAssignment, model: &SemanticModel) -> Option<SymbolId> {
    if statement.get_variables().len() != 1 || statement.values_len() != 1 {
        return None;
    }
    let variable = statement.get_variables().first()?;
    let symbol = model.resolve_identifier(variable.get_identifier())?;
    (model.symbol(symbol).kind != SymbolKind::Global && !model.symbol(symbol).is_implicit())
        .then_some(symbol)
}

fn simple_assignment_binding(
    statement: &crate::nodes::AssignStatement,
    model: &SemanticModel,
) -> Option<SymbolId> {
    if statement.variables_len() != 1 || statement.values_len() != 1 {
        return None;
    }
    let Variable::Identifier(identifier) = statement.get_variables().first()? else {
        return None;
    };
    let symbol = model.resolve_identifier(identifier)?;
    (model.symbol(symbol).kind != SymbolKind::Global && !model.symbol(symbol).is_implicit())
        .then_some(symbol)
}

fn simple_function_binding(
    statement: &FunctionStatement,
    model: &SemanticModel,
) -> Option<SymbolId> {
    let name = statement.get_name();
    if !name.get_field_names().is_empty() || name.get_method().is_some() {
        return None;
    }
    let symbol = model.resolve_identifier(name.get_name())?;
    (model.symbol(symbol).kind != SymbolKind::Global && !model.symbol(symbol).is_implicit())
        .then_some(symbol)
}

fn identifier_value(expression: &Expression, model: &SemanticModel) -> Option<SymbolId> {
    match expression {
        Expression::Identifier(identifier) => model.resolve_identifier(identifier),
        Expression::Parenthese(parenthese) => {
            identifier_value(parenthese.inner_expression(), model)
        }
        _ => None,
    }
}
fn direct_callee(prefix: &Prefix) -> Option<&Identifier> {
    match prefix {
        Prefix::Identifier(identifier) => Some(identifier),
        Prefix::Parenthese(parenthese) => match parenthese.inner_expression() {
            Expression::Identifier(identifier) => Some(identifier),
            _ => None,
        },
        Prefix::TypeInstantiation(instantiation) => direct_callee(instantiation.get_prefix()),
        _ => None,
    }
}

fn iife_function(prefix: &Prefix) -> Option<&FunctionExpression> {
    match prefix {
        Prefix::Parenthese(parenthese) => function_expression(parenthese.inner_expression()),
        Prefix::TypeInstantiation(instantiation) => iife_function(instantiation.get_prefix()),
        _ => None,
    }
}

fn function_expression(expression: &Expression) -> Option<&FunctionExpression> {
    match expression {
        Expression::Function(function) => Some(function),
        Expression::Parenthese(parenthese) => function_expression(parenthese.inner_expression()),
        _ => None,
    }
}
