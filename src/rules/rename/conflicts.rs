//! Conflict proofs for targeted renames.
//!
//! A targeted rename is safe only when no occurrence can resolve to a
//! different binding after the rewrite. The checks here combine the lexical
//! scope tree with the enclosing function's control-flow graph: declarations
//! that cannot overlap in time do not conflict, while writes, reads and
//! captures that can execute under the new name still do. Anything the model
//! or graph cannot place is rejected conservatively.

use std::collections::{HashMap, HashSet};

use crate::cfg::analysis::{Liveness, Reachability};
use crate::cfg::{
    build_chunk, build_function, BlockId, ConditionKind, ControlFlowGraph, StatementOrigin,
    Terminator,
};
use crate::nodes::{
    Block, BlockIdentity, ChildVisitor, Expression, FunctionCall, FunctionExpression,
    FunctionStatement, Identifier, LastStatement, Prefix, ReadOnlyChildren, Statement, Variable,
    VariableAssignment,
};
use crate::process::{ImmutableProcessor, ImmutableVisitor, Walk};
use crate::semantic::{ScopeId, SemanticModel, SymbolId, SymbolKind};

struct FunctionRegion {
    body: Block,
    cfg: ControlFlowGraph,
    liveness: Liveness,
    reachability: Reachability,
    metadata: ScopeMetadata,
    closure_facts: Option<ClosureFacts>,
}

impl FunctionRegion {
    fn build(block: &Block, model: &SemanticModel, function_scope: ScopeId) -> Option<Self> {
        let body = if function_scope == model.chunk_scope() {
            block.clone()
        } else {
            find_function_block(block, model, function_scope)?
        };
        let cfg = if function_scope == model.chunk_scope() {
            build_chunk(&body, model).ok()?
        } else {
            build_function(&body, model, function_scope).ok()?
        };
        let liveness = Liveness::analyze(&cfg, model).ok()?;
        let metadata = ScopeMetadata::collect(&body, model)?;
        let reachability = Reachability::analyze(&cfg);
        let closure_facts = ClosureFacts::collect(&body, model);
        Some(Self {
            body,
            cfg,
            liveness,
            reachability,
            metadata,
            closure_facts,
        })
    }

    fn context(&self, function_scope: ScopeId) -> Option<FunctionContext<'_>> {
        // A region is only useful when its body retains the structural identity
        // that analysis keyed it by.
        self.body.get_identity()?;
        Some(FunctionContext {
            cfg: &self.cfg,
            liveness: &self.liveness,
            metadata: &self.metadata,
            reachability: &self.reachability,
            function_scope,
        })
    }
}

/// Lazily builds and reuses the CFG, liveness, reachability, scope metadata and
/// closure facts of each function while a whole-file rename plan is allocated.
///
/// The plan never mutates the block or model, so one region per function scope
/// is sufficient for every symbol/candidate test in that function.
pub(super) struct RenamePlanCache<'a> {
    block: &'a Block,
    model: &'a SemanticModel,
    regions: HashMap<ScopeId, Option<FunctionRegion>>,
}

impl<'a> RenamePlanCache<'a> {
    pub(super) fn new(block: &'a Block, model: &'a SemanticModel) -> Self {
        Self {
            block,
            model,
            regions: HashMap::new(),
        }
    }

    /// Checks a candidate name against the fixed and already-assigned bindings
    /// in a whole-file rename plan, preserving the static symbol graph in
    /// unreachable code as well as runtime binding safety.
    pub(super) fn conflict_in_plan(
        &mut self,
        symbol: SymbolId,
        targets: &[SymbolId],
        globals: &[SymbolId],
    ) -> bool {
        self.conflict(symbol, targets, globals, true)
    }

    fn conflict(
        &mut self,
        symbol: SymbolId,
        targets: &[SymbolId],
        globals: &[SymbolId],
        strict: bool,
    ) -> bool {
        let Some(symbol_info) = self.model.try_symbol(symbol) else {
            return true;
        };
        let declaring = symbol_info.declaring_scope;
        let symbol_order = scope_order(self.model, declaring, symbol);

        if targets.is_empty() && globals.is_empty() {
            return false;
        }

        let Some(function_scope) = self.model.function_scope_of(declaring) else {
            return true;
        };
        if !self.ensure_region(function_scope) {
            return true;
        }

        // Cross-function outer/inner relations need the target function's
        // region. Build it only when the outer symbol actually has a use inside
        // the target scope, matching the uncached proof's short-circuit.
        for &target in targets {
            let target_scope = self.model.symbol(target).declaring_scope;
            let target_function = match self.model.function_scope_of(target_scope) {
                Some(target_function) => target_function,
                None => continue,
            };
            if target_function != function_scope
                && scope_is_within(target_scope, declaring, self.model)
                && FunctionContext::has_use_within(self.model, symbol, target_scope) == Some(true)
            {
                self.ensure_region(target_function);
            }
        }

        let Some(region) = self.region(function_scope) else {
            return true;
        };
        let Some(context) = region.context(function_scope) else {
            return true;
        };
        let closure_facts = region.closure_facts.as_ref();

        for &target in targets {
            let target_info = self.model.symbol(target);
            let target_scope = target_info.declaring_scope;
            let target_function = self.model.function_scope_of(target_scope);
            let same_function = target_function == Some(function_scope);

            let relation = if target_scope == declaring {
                let order = scope_order(self.model, declaring, target);
                if strict {
                    context.same_scope_shape_conflict(
                        self.model,
                        closure_facts,
                        symbol,
                        target,
                        symbol_order,
                        order,
                    )
                } else {
                    context.same_scope_conflict(self.model, symbol, target, symbol_order, order)
                }
            } else if scope_is_within(declaring, target_scope, self.model) {
                context.inner_symbol_outer_target(self.model, closure_facts, symbol, target, strict)
            } else if scope_is_within(target_scope, declaring, self.model) {
                context.outer_symbol_inner_target(
                    self,
                    self.model,
                    closure_facts,
                    symbol,
                    target,
                    strict,
                )
            } else {
                Some(false)
            };

            let Some(conflict) = relation else {
                return true;
            };
            if conflict {
                return true;
            }
            if strict || !same_function {
                continue;
            }

            let target_is_later = if target_scope == declaring {
                symbol_order
                    .zip(scope_order(self.model, declaring, target))
                    .is_some_and(|(symbol_order, target_order)| symbol_order < target_order)
            } else {
                scope_is_within(target_scope, declaring, self.model)
            };
            let target_is_earlier = if target_scope == declaring {
                symbol_order
                    .zip(scope_order(self.model, declaring, target))
                    .is_some_and(|(symbol_order, target_order)| target_order < symbol_order)
            } else {
                scope_is_within(declaring, target_scope, self.model)
            };

            let symbol_capture_needed = symbol_info.is_captured()
                && target_is_later
                && context.declaration_site(self.model, target, true).is_some();
            let target_capture_needed = target_info.is_captured()
                && target_is_earlier
                && context.declaration_site(self.model, symbol, true).is_some();
            if !symbol_capture_needed && !target_capture_needed {
                continue;
            }

            let Some(facts) = closure_facts else {
                return true;
            };
            if symbol_capture_needed {
                match context.captured_conflict(self.model, facts, symbol, target) {
                    Some(true) => return true,
                    Some(false) => {}
                    None => return true,
                }
            }
            if target_capture_needed {
                match context.captured_conflict(self.model, facts, target, symbol) {
                    Some(true) => return true,
                    Some(false) => {}
                    None => return true,
                }
            }
        }

        for &global in globals {
            if !strict && is_transparent_global_alias(self.model, symbol, global) {
                continue;
            }
            let conflict =
                match context.global_conflict(self.model, closure_facts, symbol, global, strict) {
                    Some(conflict) => conflict,
                    None => return true,
                };
            if conflict {
                return true;
            }
        }

        false
    }

    fn ensure_region(&mut self, function_scope: ScopeId) -> bool {
        if !self.regions.contains_key(&function_scope) {
            let region = FunctionRegion::build(self.block, self.model, function_scope);
            self.regions.insert(function_scope, region);
        }
        self.region(function_scope).is_some()
    }

    fn region(&self, function_scope: ScopeId) -> Option<&FunctionRegion> {
        self.regions.get(&function_scope).and_then(Option::as_ref)
    }
}

/// Returns whether renaming `symbol` to `new_name` would change the binding of
/// an occurrence.
pub(super) fn rename_would_conflict(
    block: &Block,
    model: &SemanticModel,
    symbol: SymbolId,
    new_name: &str,
) -> bool {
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

    let mut cache = RenamePlanCache::new(block, model);
    cache.conflict(symbol, &targets, &globals, false)
}

fn is_transparent_global_alias(model: &SemanticModel, symbol: SymbolId, global: SymbolId) -> bool {
    let Some(info) = model.try_symbol(symbol) else {
        return false;
    };
    let Some(global_info) = model.try_symbol(global) else {
        return false;
    };
    info.kind == SymbolKind::Local
        && global_info.kind == SymbolKind::Global
        && model.try_is_immutable(symbol) == Some(true)
        && model.try_immutable_alias_root(symbol) == Some(global)
        && model.global_binding_is_stable(&global_info.name)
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

    fn same_scope_shape_conflict(
        &self,
        model: &SemanticModel,
        facts: Option<&ClosureFacts>,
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
        let (earlier, later, later_site) = if symbol_order < target_order {
            (symbol, target, target_site)
        } else {
            (target, symbol, symbol_site)
        };
        if later_site.kind != SiteKind::Local {
            return Some(true);
        }

        let shadow_scope = model.symbol(later).declaring_scope;
        if self.uses_after_in_scope(model, later_site, earlier, shadow_scope)? {
            return Some(true);
        }
        let Some(facts) = facts else {
            return if self.has_nested_function_use(model, earlier, shadow_scope)? {
                None
            } else {
                Some(false)
            };
        };
        self.nested_function_uses_after(model, facts, later_site, later, earlier, true)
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
        cache: &RenamePlanCache<'_>,
        model: &SemanticModel,
        facts: Option<&ClosureFacts>,
        symbol: SymbolId,
        target: SymbolId,
        strict: bool,
    ) -> Option<bool> {
        let target_scope = model.symbol(target).declaring_scope;
        if !Self::has_use_within(model, symbol, target_scope)? {
            return Some(false);
        }

        let target_function = model.function_scope_of(target_scope)?;
        if target_function != self.function_scope {
            return self.outer_symbol_inner_target_cross(cache, model, symbol, target, strict);
        }

        self.declaration_site(model, target, false)?;
        let Some(target_site) = self.declaration_site(model, target, !strict) else {
            // A declaration that cannot execute never shadows the outer
            // binding in the runtime proof.
            return Some(false);
        };
        if self.uses_after_in_scope(model, target_site, symbol, target_scope)? {
            return Some(true);
        }
        if !strict {
            return Some(false);
        }
        let Some(facts) = facts else {
            return if self.has_nested_function_use(model, symbol, target_scope)? {
                None
            } else {
                Some(false)
            };
        };
        self.nested_function_uses_after(model, facts, target_site, target, symbol, true)
    }

    fn outer_symbol_inner_target_cross(
        &self,
        cache: &RenamePlanCache<'_>,
        model: &SemanticModel,
        symbol: SymbolId,
        target: SymbolId,
        strict: bool,
    ) -> Option<bool> {
        let target_scope = model.symbol(target).declaring_scope;
        let target_function = model.function_scope_of(target_scope)?;
        let target_region = cache.region(target_function)?;
        let context = target_region.context(target_function)?;

        context.declaration_site(model, target, false)?;
        let Some(target_site) = context.declaration_site(model, target, !strict) else {
            return Some(false);
        };
        if context.uses_after_in_scope(model, target_site, symbol, target_scope)? {
            return Some(true);
        }

        let Some(facts) = target_region.closure_facts.as_ref() else {
            return if context.has_nested_function_use(model, symbol, target_scope)? {
                None
            } else {
                Some(false)
            };
        };
        context.nested_function_uses_after(model, facts, target_site, target, symbol, strict)
    }

    fn inner_symbol_outer_target(
        &self,
        model: &SemanticModel,
        facts: Option<&ClosureFacts>,
        symbol: SymbolId,
        target: SymbolId,
        strict: bool,
    ) -> Option<bool> {
        let shadow_scope = model.symbol(symbol).declaring_scope;
        if !Self::has_use_within(model, target, shadow_scope)? {
            return Some(false);
        }

        self.declaration_site(model, symbol, false)?;
        let Some(symbol_site) = self.declaration_site(model, symbol, !strict) else {
            return Some(false);
        };
        if self.uses_after_in_scope(model, symbol_site, target, shadow_scope)? {
            return Some(true);
        }

        let Some(facts) = facts else {
            return if self.has_nested_function_use(model, target, shadow_scope)? {
                None
            } else {
                Some(false)
            };
        };
        self.nested_function_uses_after(model, facts, symbol_site, symbol, target, strict)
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

    fn has_use_within(model: &SemanticModel, symbol: SymbolId, scope: ScopeId) -> Option<bool> {
        let uses = model.try_uses_of(symbol)?;
        Some(
            uses.iter()
                .any(|usage| scope_is_within(usage.scope, scope, model)),
        )
    }

    fn has_nested_function_use(
        &self,
        model: &SemanticModel,
        symbol: SymbolId,
        shadow_scope: ScopeId,
    ) -> Option<bool> {
        let uses = model.try_uses_of(symbol)?;
        Some(uses.iter().any(|usage| {
            scope_is_within(usage.scope, shadow_scope, model)
                && model
                    .function_scope_of(usage.scope)
                    .is_some_and(|function| function != self.function_scope)
        }))
    }

    /// Checks uses of `use_symbol` inside closures nested in `shadow_scope`
    /// whose creation point is after the shadowing binding becomes visible.
    fn nested_function_uses_after(
        &self,
        model: &SemanticModel,
        facts: &ClosureFacts,
        boundary: DeclarationSite,
        shadow_symbol: SymbolId,
        use_symbol: SymbolId,
        strict: bool,
    ) -> Option<bool> {
        let shadow_scope = model.symbol(shadow_symbol).declaring_scope;
        for usage in model.try_uses_of(use_symbol)? {
            if !scope_is_within(usage.scope, shadow_scope, model) {
                continue;
            }
            let use_function = model.function_scope_of(usage.scope)?;
            if use_function == self.function_scope {
                // Direct uses are covered by the CFG statement scan.
                continue;
            }
            let index = facts.closure_by_scope(use_function)?;
            let root = facts.root(index)?;
            let record = facts.record(root)?;
            if !self
                .metadata
                .origin_is_within(record.creation, shadow_scope, model)
            {
                continue;
            }
            if !self
                .metadata
                .binding_visible_at(model, shadow_symbol, boundary, record.creation)?
            {
                continue;
            }
            if boundary.origin == Some(record.creation) || strict {
                return Some(true);
            }
            let creation = self.metadata.point_of(self.cfg, record.creation)?;
            if self.reachable_after(boundary, creation) {
                return Some(true);
            }
        }
        Some(false)
    }

    fn global_conflict(
        &self,
        model: &SemanticModel,
        facts: Option<&ClosureFacts>,
        symbol: SymbolId,
        global: SymbolId,
        strict: bool,
    ) -> Option<bool> {
        self.declaration_site(model, symbol, false)?;
        let Some(site) = self.declaration_site(model, symbol, !strict) else {
            return Some(false);
        };
        let declaring = model.symbol(symbol).declaring_scope;

        for usage in model.try_uses_of(global)? {
            if !scope_is_within(usage.scope, declaring, model) {
                continue;
            }
            let use_function = model.function_scope_of(usage.scope)?;
            if use_function == self.function_scope {
                continue;
            }
            let facts = facts?;
            let index = facts.closure_by_scope(use_function)?;
            let root = facts.root(index)?;
            let record = facts.record(root)?;
            if !self
                .metadata
                .origin_is_within(record.creation, declaring, model)
            {
                continue;
            }
            if !self
                .metadata
                .binding_visible_at(model, symbol, site, record.creation)?
            {
                continue;
            }
            if site.origin == Some(record.creation) || strict {
                return Some(true);
            }
            let creation = self.metadata.point_of(self.cfg, record.creation)?;
            if self.reachable_after(site, creation) {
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
    repeat_condition_block: HashMap<StatementOrigin, BlockIdentity>,
    block_parent: HashMap<BlockIdentity, (BlockIdentity, u32)>,
    local_functions: HashSet<StatementOrigin>,
}

impl ScopeMetadata {
    fn collect(block: &Block, model: &SemanticModel) -> Option<Self> {
        let mut metadata = Self {
            origin_scope: HashMap::new(),
            repeat_condition_scope: HashMap::new(),
            repeat_condition_block: HashMap::new(),
            block_parent: HashMap::new(),
            local_functions: HashSet::new(),
        };
        metadata.collect_block(block, model)?;
        Some(metadata)
    }

    fn collect_child(
        &mut self,
        block: &Block,
        parent: BlockIdentity,
        index: usize,
        model: &SemanticModel,
    ) -> Option<()> {
        let identity = block.get_identity()?;
        self.block_parent.insert(identity, (parent, index as u32));
        self.collect_block(block, model)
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
                Statement::Do(statement) => {
                    self.collect_child(statement.get_block(), identity, index, model)?
                }
                Statement::GenericFor(statement) => {
                    self.collect_child(statement.get_block(), identity, index, model)?;
                }
                Statement::If(statement) => {
                    for branch in statement.iter_branches() {
                        self.collect_child(branch.get_block(), identity, index, model)?;
                    }
                    if let Some(block) = statement.get_else_block() {
                        self.collect_child(block, identity, index, model)?;
                    }
                }
                Statement::LocalFunction(_) => {
                    self.local_functions.insert(origin);
                }
                Statement::NumericFor(statement) => {
                    self.collect_child(statement.get_block(), identity, index, model)?;
                }
                Statement::Repeat(statement) => {
                    let body = statement.get_block();
                    let body_scope = model.try_scope_of(body).ok()?;
                    let body_identity = body.get_identity()?;
                    self.repeat_condition_scope.insert(origin, body_scope);
                    self.repeat_condition_block.insert(origin, body_identity);
                    self.collect_child(body, identity, index, model)?;
                }
                Statement::While(statement) => {
                    self.collect_child(statement.get_block(), identity, index, model)?;
                }
                Statement::Assign(_)
                | Statement::Call(_)
                | Statement::CompoundAssign(_)
                | Statement::Function(_)
                | Statement::Goto(_)
                | Statement::Label(_)
                | Statement::LocalAssign(_)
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

    /// Returns whether an origin is lexically inside `scope`, including the
    /// repeat body's condition (whose CFG origin lives in the parent block).
    fn origin_is_within(
        &self,
        origin: StatementOrigin,
        scope: ScopeId,
        model: &SemanticModel,
    ) -> bool {
        if self
            .scope_of(origin)
            .is_some_and(|origin_scope| scope_is_within(origin_scope, scope, model))
        {
            return true;
        }
        self.repeat_condition_scope
            .get(&origin)
            .is_some_and(|body_scope| scope_is_within(*body_scope, scope, model))
    }

    /// Returns whether a local, parameter or iteration binding is lexically in
    /// scope at `origin`.
    fn binding_visible_at(
        &self,
        model: &SemanticModel,
        symbol: SymbolId,
        site: DeclarationSite,
        origin: StatementOrigin,
    ) -> Option<bool> {
        let info = model.try_symbol(symbol)?;
        if matches!(site.kind, SiteKind::Parameter | SiteKind::Iteration) {
            if let Some(origin_scope) = self.scope_of(origin) {
                if scope_is_within(origin_scope, info.declaring_scope, model) {
                    return Some(true);
                }
            }
            return Some(
                self.repeat_condition_scope
                    .get(&origin)
                    .is_some_and(|body_scope| {
                        scope_is_within(*body_scope, info.declaring_scope, model)
                    }),
            );
        }

        let declaration = site.origin?;
        if declaration == origin {
            return Some(self.local_functions.contains(&declaration));
        }
        if self.repeat_condition_block.get(&origin) == Some(&declaration.block) {
            // Every statement in a repeat body is before its `until` condition;
            // only locals declared directly in that body remain in scope.
            return Some(true);
        }
        if origin.block == declaration.block {
            return Some(
                origin.index > declaration.index
                    || (origin.index == declaration.index
                        && self.local_functions.contains(&declaration)),
            );
        }

        let mut current = origin.block;
        for _ in 0..self.block_parent.len().saturating_add(1) {
            let Some((parent, statement)) = self.block_parent.get(&current).copied() else {
                return Some(false);
            };
            if parent == declaration.block {
                return Some(
                    statement > declaration.index
                        || (statement == declaration.index
                            && self.local_functions.contains(&declaration)),
                );
            }
            current = parent;
        }
        Some(false)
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
