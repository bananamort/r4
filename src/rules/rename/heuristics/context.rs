//! Read-only multi-node usage indexing and budgeted single-symbol context
//! extraction.
//!
//! [`UsageIndex`] collects declaration order, upstream symbol references,
//! module-return exports (`return { Runner = v0 }` / `M.Runner = v0; return M`),
//! downstream method calls, property reads, and compact usage snippets in a
//! single read-only walk over a [`Block`] and [`SemanticModel`].
//! [`extract_symbol_context`] packages those signals into a budgeted
//! [`UnresolvedSymbolContext`] for a single-symbol resolver.

use std::collections::{HashMap, HashSet};

use crate::generator::{LuaGenerator, ReadableLuaGenerator};
use crate::nodes::{
    Arguments, AssignStatement, Block, Expression, FunctionAssignment, FunctionCall,
    FunctionExpression, FunctionReturnType, FunctionStatement, FunctionVariadicType,
    GenericForStatement, Identifier, InterpolationSegment, LastStatement, NumericForStatement,
    Prefix, Statement, TableEntry, TableExpression, Type, TypedIdentifier, Variable,
    VariableAssignment,
};
use crate::process::{ImmutableProcessor, ImmutableVisitor, Walk};
use crate::rules::rename::globals::ENVIRONMENT_NAME;
use crate::rules::rename::variables::validate_identifiers;
use crate::semantic::{SemanticModel, SymbolId, SymbolKind};

use super::exact::catalog::{is_roblox_api_event, is_roblox_api_method, is_roblox_api_property};
use super::exact::stdlib::is_reserved_global_name;
use super::names;
use super::open::is_rejected_open_name;
use super::support::{
    constant_string, direct_identifier, member_access, method_call_parts, prefix_member_access,
    unwrap_expression, variable_member_access,
};
use super::{compound_style, HeuristicError, HeuristicOptions, GENERIC_ENTITY_QUALIFIERS};

const GENERIC_EXPORT_NAMES: &[&str] = &[
    "callback",
    "class",
    "classname",
    "data",
    "default",
    "func",
    "handler",
    "index",
    "init",
    "input",
    "interface",
    "item",
    "key",
    "load",
    "main",
    "module",
    "name",
    "next",
    "output",
    "parent",
    "private",
    "public",
    "result",
    "self",
    "service",
    "story",
    "system",
    "target",
    "type",
    "value",
];

/// Budget parameters for [`extract_symbol_context`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolContextOptions {
    /// Maximum number of upstream local definition lines to include.
    pub max_upstream_defs: usize,
    /// Maximum number of forward usage lines to include.
    pub max_forward_uses: usize,
    /// Maximum character budget for the combined [`UnresolvedSymbolContext::snippet`].
    pub max_chars: usize,
}

impl Default for SymbolContextOptions {
    fn default() -> Self {
        Self {
            max_upstream_defs: 6,
            max_forward_uses: 8,
            max_chars: 2_000,
        }
    }
}

/// High-signal declaration, upstream, and forward usage context for one symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnresolvedSymbolContext {
    /// The target symbol.
    pub symbol: SymbolId,
    /// The symbol's current identifier spelling.
    pub current_name: String,
    /// Compact rendered declaration for `symbol`.
    pub declaration: String,
    /// Compact rendered definitions of upstream local symbols referenced by the
    /// declaration.
    pub upstream_definitions: Vec<String>,
    /// Compact rendered forward statements that reference `symbol`.
    pub forward_usages: Vec<String>,
    /// Distinct method names invoked directly on `symbol`.
    pub method_calls: Vec<String>,
    /// Distinct non-call property/field names read directly from `symbol`.
    pub property_reads: Vec<String>,
    /// Clean module-return export keys where `symbol` is directly assigned.
    pub export_fields: Vec<String>,
    /// Combined snippet trimmed to [`SymbolContextOptions::max_chars`].
    pub snippet: String,
}

/// Extracts budgeted declaration, upstream, and forward usage context for one
/// symbol without mutating `block`.
pub fn extract_symbol_context(
    block: &Block,
    model: &SemanticModel,
    symbol: SymbolId,
    options: &SymbolContextOptions,
) -> Result<UnresolvedSymbolContext, HeuristicError> {
    if model.symbols.get(symbol.index()).map(|info| info.id) != Some(symbol) {
        return Err(HeuristicError::UnknownSymbol);
    }
    validate_identifiers(block, model)?;
    let index = UsageIndex::build(block, model);
    Ok(index.extract_context(model, symbol, options))
}

#[derive(Default)]
pub(crate) struct UsageIndex {
    declaration_order: Vec<SymbolId>,
    declaration_seen: HashSet<SymbolId>,
    declarations: HashMap<SymbolId, String>,
    declaration_refs: HashMap<SymbolId, Vec<SymbolId>>,
    top_level_functions: HashSet<SymbolId>,
    module_exports: HashMap<SymbolId, Vec<String>>,
    heuristic_exports: HashMap<SymbolId, Vec<String>>,
    method_calls: HashMap<SymbolId, Vec<String>>,
    property_reads: HashMap<SymbolId, Vec<String>>,
    forward_usages: HashMap<SymbolId, Vec<String>>,
}

impl UsageIndex {
    pub(crate) fn build(block: &Block, model: &SemanticModel) -> Self {
        let returned_module = returned_module_symbol(block, model);
        let mut index = Self::default();
        index.collect_return_table_exports(block, model);
        let mut builder = IndexBuilder {
            model,
            returned_module,
            depth: 0,
            index: &mut index,
        };
        builder.walk_block(block);
        index
    }

    pub(crate) fn declaration_order(&self) -> &[SymbolId] {
        &self.declaration_order
    }

    pub(crate) fn declaration_refs(&self, symbol: SymbolId) -> &[SymbolId] {
        self.declaration_refs
            .get(&symbol)
            .map_or(&[], Vec::as_slice)
    }

    /// Returns a clean name inferred from unambiguous top-level function
    /// module exports (`return { HandleClick = fn }` or `M.HandleClick = fn; return M`).
    pub(crate) fn inferred_export_name(
        &self,
        symbol: SymbolId,
        model: &SemanticModel,
        options: &HeuristicOptions,
    ) -> Option<String> {
        if !self.top_level_functions.contains(&symbol) {
            return None;
        }
        let fields = self.heuristic_exports.get(&symbol)?;
        if fields.is_empty() {
            return None;
        }
        let style = compound_style(options);
        let mut agreed: Option<String> = None;
        for field in fields {
            if field.len() < 4
                || field.starts_with('_')
                || is_roblox_api_property(field)
                || is_roblox_api_method(field)
                || is_roblox_api_event(field)
            {
                return None;
            }
            let lower = field.to_ascii_lowercase();
            if GENERIC_EXPORT_NAMES.contains(&lower.as_str())
                || GENERIC_ENTITY_QUALIFIERS.contains(&lower.as_str())
            {
                return None;
            }
            let formatted = names::format_text(field, style)?;
            if formatted == ENVIRONMENT_NAME
                || is_reserved_global_name(&formatted, model.dialect())
                || is_rejected_open_name(&formatted)
            {
                return None;
            }
            match &agreed {
                Some(existing) if existing != &formatted => return None,
                Some(_) => {}
                None => agreed = Some(formatted),
            }
        }
        agreed
    }

    pub(crate) fn extract_context(
        &self,
        model: &SemanticModel,
        symbol: SymbolId,
        options: &SymbolContextOptions,
    ) -> UnresolvedSymbolContext {
        let current_name = model.symbol(symbol).name.clone();
        let declaration = self.declarations.get(&symbol).cloned().unwrap_or_default();

        let mut upstream_symbols = Vec::new();
        let mut visited = HashSet::new();
        visited.insert(symbol);
        let mut frontier: Vec<SymbolId> = self.declaration_refs(symbol).to_vec();
        let mut depth = 0_usize;
        while !frontier.is_empty()
            && depth < 2
            && upstream_symbols.len() < options.max_upstream_defs
        {
            let mut next = Vec::new();
            for dep in frontier {
                if !visited.insert(dep) {
                    continue;
                }
                upstream_symbols.push(dep);
                if upstream_symbols.len() >= options.max_upstream_defs {
                    break;
                }
                next.extend_from_slice(self.declaration_refs(dep));
            }
            frontier = next;
            depth += 1;
        }
        let order_rank: HashMap<SymbolId, usize> = self
            .declaration_order
            .iter()
            .enumerate()
            .map(|(rank, &id)| (id, rank))
            .collect();
        upstream_symbols.sort_by_key(|id| order_rank.get(id).copied().unwrap_or(usize::MAX));

        let upstream_definitions: Vec<String> = upstream_symbols
            .into_iter()
            .filter_map(|id| self.declarations.get(&id).cloned())
            .filter(|line| !line.is_empty())
            .take(options.max_upstream_defs)
            .collect();

        let forward_usages: Vec<String> = self
            .forward_usages
            .get(&symbol)
            .into_iter()
            .flatten()
            .take(options.max_forward_uses)
            .cloned()
            .collect();

        let method_calls = self.method_calls.get(&symbol).cloned().unwrap_or_default();
        let property_reads = self
            .property_reads
            .get(&symbol)
            .cloned()
            .unwrap_or_default();
        let export_fields = self
            .module_exports
            .get(&symbol)
            .cloned()
            .unwrap_or_default();

        let snippet = build_snippet(
            &upstream_definitions,
            &declaration,
            &forward_usages,
            options.max_chars,
        );

        UnresolvedSymbolContext {
            symbol,
            current_name,
            declaration,
            upstream_definitions,
            forward_usages,
            method_calls,
            property_reads,
            export_fields,
            snippet,
        }
    }

    fn record_declaration(
        &mut self,
        model: &SemanticModel,
        symbol: SymbolId,
        declaration: String,
        refs: Vec<SymbolId>,
    ) {
        if !is_renamable_symbol(model, symbol) {
            return;
        }
        if self.declaration_seen.insert(symbol) {
            self.declaration_order.push(symbol);
        }
        self.declarations.entry(symbol).or_insert(declaration);
        let entry = self.declaration_refs.entry(symbol).or_default();
        for dep in refs {
            if dep != symbol && is_renamable_symbol(model, dep) && !entry.contains(&dep) {
                entry.push(dep);
            }
        }
    }

    fn record_export(&mut self, symbol: SymbolId, field: String) {
        let entry = self.module_exports.entry(symbol).or_default();
        if !entry.contains(&field) {
            entry.push(field);
        }
    }

    fn record_heuristic_export(&mut self, symbol: SymbolId, field: String) {
        let entry = self.heuristic_exports.entry(symbol).or_default();
        if !entry.contains(&field) {
            entry.push(field);
        }
    }

    fn record_method_call(&mut self, symbol: SymbolId, method: String) {
        let entry = self.method_calls.entry(symbol).or_default();
        if !entry.contains(&method) {
            entry.push(method);
        }
    }

    fn record_property_read(&mut self, symbol: SymbolId, property: String) {
        let entry = self.property_reads.entry(symbol).or_default();
        if !entry.contains(&property) {
            entry.push(property);
        }
    }

    fn record_forward_usage(&mut self, symbol: SymbolId, line: String) {
        if line.is_empty() {
            return;
        }
        let entry = self.forward_usages.entry(symbol).or_default();
        if entry.last() != Some(&line) {
            entry.push(line);
        }
    }

    fn collect_return_table_exports(&mut self, block: &Block, model: &SemanticModel) {
        let Some(LastStatement::Return(ret)) = block.get_last_statement() else {
            return;
        };
        let mut values = ret.iter_expressions();
        let Some(first) = values.next() else {
            return;
        };
        if values.next().is_some() {
            return;
        }
        let Expression::Table(table) = unwrap_expression(first) else {
            return;
        };
        self.collect_table_exports(table, model);
    }

    fn collect_table_exports(&mut self, table: &TableExpression, model: &SemanticModel) {
        let pure = is_pure_export_table(table);
        for entry in table.iter_entries() {
            let (field, value) = match entry {
                TableEntry::Field(field_entry) => (
                    field_entry.get_field().get_name().clone(),
                    field_entry.get_value(),
                ),
                TableEntry::Index(index_entry) => {
                    let Some(key) = constant_string(index_entry.get_key()) else {
                        continue;
                    };
                    (key, index_entry.get_value())
                }
                TableEntry::Value(_) => continue,
            };
            let Expression::Identifier(identifier) = unwrap_expression(value) else {
                continue;
            };
            let Some(symbol) = model.resolve_identifier(identifier) else {
                continue;
            };
            if is_renamable_symbol(model, symbol) {
                if pure {
                    self.record_heuristic_export(symbol, field.clone());
                }
                self.record_export(symbol, field);
            }
        }
    }
}

fn is_pure_export_table(table: &TableExpression) -> bool {
    let mut non_empty = false;
    for entry in table.iter_entries() {
        non_empty = true;
        let value = match entry {
            TableEntry::Field(field_entry) => field_entry.get_value(),
            TableEntry::Index(index_entry) => {
                if constant_string(index_entry.get_key()).is_none() {
                    return false;
                }
                index_entry.get_value()
            }
            TableEntry::Value(_) => return false,
        };
        if !matches!(
            unwrap_expression(value),
            Expression::Identifier(_) | Expression::Function(_)
        ) {
            return false;
        }
    }
    non_empty
}

pub(crate) fn is_renamable_symbol(model: &SemanticModel, symbol: SymbolId) -> bool {
    let Some(info) = model.try_symbol(symbol) else {
        return false;
    };
    info.kind != SymbolKind::Global
        && !info.is_implicit()
        && info.name != ENVIRONMENT_NAME
        && info.name != "_"
}

fn returned_module_symbol(block: &Block, model: &SemanticModel) -> Option<SymbolId> {
    let LastStatement::Return(ret) = block.get_last_statement()? else {
        return None;
    };
    let mut values = ret.iter_expressions();
    let first = values.next()?;
    if values.next().is_some() {
        return None;
    }
    let Expression::Identifier(identifier) = unwrap_expression(first) else {
        return None;
    };
    let symbol = model.resolve_identifier(identifier)?;
    (model.symbol(symbol).kind != SymbolKind::Global).then_some(symbol)
}

struct IndexBuilder<'a> {
    model: &'a SemanticModel,
    returned_module: Option<SymbolId>,
    depth: usize,
    index: &'a mut UsageIndex,
}

impl IndexBuilder<'_> {
    fn walk_block(&mut self, block: &Block) {
        for statement in block.iter_statements() {
            self.visit_statement(statement);
        }
        if let Some(last) = block.get_last_statement() {
            self.visit_last_statement(last);
        }
    }

    fn walk_nested_block(&mut self, block: &Block) {
        self.depth += 1;
        self.walk_block(block);
        self.depth -= 1;
    }

    fn visit_statement(&mut self, statement: &Statement) {
        match statement {
            Statement::LocalAssign(assign) => {
                self.record_local_assign(assign);
                for value in assign.iter_values() {
                    self.scan_signals_in_expression(value);
                    self.walk_nested_functions_in_expression(value);
                }
            }
            Statement::LocalFunction(function) => {
                self.record_local_function(function);
                self.walk_nested_block(function.get_block());
            }
            Statement::Function(function) => {
                self.record_function_statement(function);
                self.walk_nested_block(function.get_block());
            }
            Statement::Assign(assign) => {
                self.record_module_assign_exports(assign);
                let line = render_statement(statement);
                let mut refs = Vec::new();
                for variable in assign.iter_variables() {
                    collect_variable_refs(variable, self.model, &mut refs);
                }
                for value in assign.iter_values() {
                    collect_expression_refs(value, self.model, &mut refs);
                }
                for sym in refs {
                    self.index.record_forward_usage(sym, line.clone());
                }
                for variable in assign.iter_variables() {
                    self.scan_signals_in_variable(variable);
                    self.walk_nested_functions_in_variable(variable);
                }
                for value in assign.iter_values() {
                    self.scan_signals_in_expression(value);
                    self.walk_nested_functions_in_expression(value);
                }
            }
            Statement::CompoundAssign(assign) => {
                let line = render_statement(statement);
                let mut refs = Vec::new();
                collect_variable_refs(assign.get_variable(), self.model, &mut refs);
                collect_expression_refs(assign.get_value(), self.model, &mut refs);
                for sym in refs {
                    self.index.record_forward_usage(sym, line.clone());
                }
                self.scan_signals_in_variable(assign.get_variable());
                self.walk_nested_functions_in_variable(assign.get_variable());
                self.scan_signals_in_expression(assign.get_value());
                self.walk_nested_functions_in_expression(assign.get_value());
            }
            Statement::Call(call) => {
                let line = render_statement(statement);
                let mut refs = Vec::new();
                collect_call_refs(call, self.model, &mut refs);
                for sym in refs {
                    self.index.record_forward_usage(sym, line.clone());
                }
                self.scan_signals_in_call(call);
                self.walk_nested_functions_in_call(call);
            }
            Statement::Do(do_stmt) => self.walk_nested_block(do_stmt.get_block()),
            Statement::If(if_stmt) => {
                for branch in if_stmt.iter_branches() {
                    let cond = format!("if {} then", render_expression(branch.get_condition()));
                    let mut refs = Vec::new();
                    collect_expression_refs(branch.get_condition(), self.model, &mut refs);
                    for sym in refs {
                        self.index.record_forward_usage(sym, cond.clone());
                    }
                    self.scan_signals_in_expression(branch.get_condition());
                    self.walk_nested_functions_in_expression(branch.get_condition());
                    self.walk_nested_block(branch.get_block());
                }
                if let Some(else_block) = if_stmt.get_else_block() {
                    self.walk_nested_block(else_block);
                }
            }
            Statement::While(while_stmt) => {
                let cond = format!("while {} do", render_expression(while_stmt.get_condition()));
                let mut refs = Vec::new();
                collect_expression_refs(while_stmt.get_condition(), self.model, &mut refs);
                for sym in refs {
                    self.index.record_forward_usage(sym, cond.clone());
                }
                self.scan_signals_in_expression(while_stmt.get_condition());
                self.walk_nested_functions_in_expression(while_stmt.get_condition());
                self.walk_nested_block(while_stmt.get_block());
            }
            Statement::Repeat(repeat_stmt) => {
                self.walk_nested_block(repeat_stmt.get_block());
                let cond = format!("until {}", render_expression(repeat_stmt.get_condition()));
                let mut refs = Vec::new();
                collect_expression_refs(repeat_stmt.get_condition(), self.model, &mut refs);
                for sym in refs {
                    self.index.record_forward_usage(sym, cond.clone());
                }
                self.scan_signals_in_expression(repeat_stmt.get_condition());
                self.walk_nested_functions_in_expression(repeat_stmt.get_condition());
            }
            Statement::NumericFor(for_stmt) => {
                self.record_numeric_for(for_stmt);
                self.walk_nested_block(for_stmt.get_block());
            }
            Statement::GenericFor(for_stmt) => {
                self.record_generic_for(for_stmt);
                self.walk_nested_block(for_stmt.get_block());
            }
            Statement::Label(_)
            | Statement::Goto(_)
            | Statement::TypeDeclaration(_)
            | Statement::TypeFunction(_) => {}
        }
    }

    fn visit_last_statement(&mut self, last: &LastStatement) {
        if let LastStatement::Return(ret) = last {
            let line = render_last_statement(last);
            let mut refs = Vec::new();
            for expr in ret.iter_expressions() {
                collect_expression_refs(expr, self.model, &mut refs);
            }
            for sym in refs {
                self.index.record_forward_usage(sym, line.clone());
            }
            for expr in ret.iter_expressions() {
                self.scan_signals_in_expression(expr);
                self.walk_nested_functions_in_expression(expr);
            }
        }
    }

    fn record_local_assign(&mut self, assign: &VariableAssignment) {
        let full_line = render_statement(&Statement::LocalAssign(assign.clone()));
        let values: Vec<&Expression> = assign.iter_values().collect();
        let multi_return_tail = values
            .last()
            .copied()
            .filter(|value| expression_can_multi_return(value));
        let mut declared = HashSet::new();

        for (position, variable) in assign.iter_variables().enumerate() {
            let Some(symbol) = self.model.resolve_identifier(variable.get_identifier()) else {
                continue;
            };
            declared.insert(symbol);
            let mut refs = Vec::new();
            let decl = if let Some(value) = values.get(position) {
                if self.depth == 0
                    && is_renamable_symbol(self.model, symbol)
                    && matches!(unwrap_expression(value), Expression::Function(_))
                {
                    self.index.top_level_functions.insert(symbol);
                }
                collect_expression_refs(value, self.model, &mut refs);
                if position + 1 == values.len()
                    && values.len() < assign.variables_len()
                    && multi_return_tail.is_some()
                {
                    full_line.clone()
                } else {
                    format!(
                        "local {} = {}",
                        render_typed_identifier(variable),
                        render_expression(value)
                    )
                }
            } else if let Some(tail) = multi_return_tail {
                collect_expression_refs(tail, self.model, &mut refs);
                full_line.clone()
            } else {
                format!("local {}", render_typed_identifier(variable))
            };
            self.index
                .record_declaration(self.model, symbol, decl, refs);
        }

        let mut rhs_refs = Vec::new();
        for value in values {
            collect_expression_refs(value, self.model, &mut rhs_refs);
        }
        for sym in rhs_refs {
            if !declared.contains(&sym) {
                self.index.record_forward_usage(sym, full_line.clone());
            }
        }
    }

    fn record_local_function(&mut self, function: &FunctionAssignment) {
        let signature = render_function_signature(
            function.iter_parameters(),
            function.is_variadic(),
            function.get_variadic_type(),
            function.get_return_type(),
        );
        let header = format!(
            "local function {}{signature}",
            function.get_identifier().get_name()
        );
        if let Some(symbol) = self.model.resolve_identifier(function.get_identifier()) {
            if self.depth == 0 && is_renamable_symbol(self.model, symbol) {
                self.index.top_level_functions.insert(symbol);
            }
            self.index
                .record_declaration(self.model, symbol, header.clone(), Vec::new());
        }
        for param in function.iter_parameters() {
            if let Some(symbol) = self.model.resolve_identifier(param.get_identifier()) {
                self.index
                    .record_declaration(self.model, symbol, header.clone(), Vec::new());
            }
        }
    }

    fn record_function_statement(&mut self, function: &FunctionStatement) {
        let signature = render_function_signature(
            function.iter_parameters(),
            function.is_variadic(),
            function.get_variadic_type(),
            function.get_return_type(),
        );
        let mut header_name = function.get_name().get_name().get_name().clone();
        for field in function.get_name().get_field_names() {
            header_name.push('.');
            header_name.push_str(field.get_name());
        }
        if let Some(method) = function.get_name().get_method() {
            header_name.push(':');
            header_name.push_str(method.get_name());
        }
        let header = format!("function {header_name}{signature}");
        let mut name_refs = Vec::new();
        if let Some(base) = self
            .model
            .resolve_identifier(function.get_name().get_name())
        {
            if is_renamable_symbol(self.model, base) {
                name_refs.push(base);
                self.index.record_forward_usage(base, header.clone());
            }
        }
        for param in function.iter_parameters() {
            if let Some(symbol) = self.model.resolve_identifier(param.get_identifier()) {
                self.index.record_declaration(
                    self.model,
                    symbol,
                    header.clone(),
                    name_refs.clone(),
                );
            }
        }
    }

    fn record_numeric_for(&mut self, for_stmt: &NumericForStatement) {
        let mut header = format!(
            "for {} = {}, {}",
            render_typed_identifier(for_stmt.get_identifier()),
            render_expression(for_stmt.get_start()),
            render_expression(for_stmt.get_end())
        );
        let mut refs = Vec::new();
        collect_expression_refs(for_stmt.get_start(), self.model, &mut refs);
        collect_expression_refs(for_stmt.get_end(), self.model, &mut refs);
        if let Some(step) = for_stmt.get_step() {
            header.push_str(", ");
            header.push_str(&render_expression(step));
            collect_expression_refs(step, self.model, &mut refs);
        }
        header.push_str(" do");
        for &sym in &refs {
            self.index.record_forward_usage(sym, header.clone());
        }
        if let Some(symbol) = self
            .model
            .resolve_identifier(for_stmt.get_identifier().get_identifier())
        {
            self.index
                .record_declaration(self.model, symbol, header, refs);
        }
        self.scan_signals_in_expression(for_stmt.get_start());
        self.walk_nested_functions_in_expression(for_stmt.get_start());
        self.scan_signals_in_expression(for_stmt.get_end());
        self.walk_nested_functions_in_expression(for_stmt.get_end());
        if let Some(step) = for_stmt.get_step() {
            self.scan_signals_in_expression(step);
            self.walk_nested_functions_in_expression(step);
        }
    }

    fn record_generic_for(&mut self, for_stmt: &GenericForStatement) {
        let names: Vec<String> = for_stmt
            .iter_identifiers()
            .map(render_typed_identifier)
            .collect();
        let exprs: Vec<String> = for_stmt.iter_expressions().map(render_expression).collect();
        let header = format!("for {} in {} do", names.join(", "), exprs.join(", "));
        let mut refs = Vec::new();
        for expr in for_stmt.iter_expressions() {
            collect_expression_refs(expr, self.model, &mut refs);
            self.scan_signals_in_expression(expr);
            self.walk_nested_functions_in_expression(expr);
        }
        for &sym in &refs {
            self.index.record_forward_usage(sym, header.clone());
        }
        for id in for_stmt.iter_identifiers() {
            if let Some(symbol) = self.model.resolve_identifier(id.get_identifier()) {
                self.index
                    .record_declaration(self.model, symbol, header.clone(), refs.clone());
            }
        }
    }

    fn record_module_assign_exports(&mut self, assign: &AssignStatement) {
        if self.depth != 0 {
            return;
        }
        let Some(module_symbol) = self.returned_module else {
            return;
        };
        for (variable, value) in assign.iter_variables().zip(assign.iter_values()) {
            let Some((prefix, field)) = variable_member_access(variable) else {
                continue;
            };
            let Some(base_id) = direct_identifier(prefix) else {
                continue;
            };
            if self.model.resolve_identifier(base_id) != Some(module_symbol) {
                continue;
            }
            let Expression::Identifier(rhs_id) = unwrap_expression(value) else {
                continue;
            };
            let Some(rhs_symbol) = self.model.resolve_identifier(rhs_id) else {
                continue;
            };
            if is_renamable_symbol(self.model, rhs_symbol) {
                self.index
                    .record_heuristic_export(rhs_symbol, field.clone());
                self.index.record_export(rhs_symbol, field);
            }
        }
    }

    fn scan_signals_in_expression(&mut self, expression: &Expression) {
        let mut scanner = SignalScanner {
            model: self.model,
            index: self.index,
        };
        Walk::visit_expression(expression, &mut scanner);
    }

    fn scan_signals_in_variable(&mut self, variable: &Variable) {
        let mut scanner = SignalScanner {
            model: self.model,
            index: self.index,
        };
        Walk::visit_variable(variable, &mut scanner);
    }

    fn scan_signals_in_call(&mut self, call: &FunctionCall) {
        let mut scanner = SignalScanner {
            model: self.model,
            index: self.index,
        };
        Walk::visit_function_call(call, &mut scanner);
    }

    fn walk_nested_functions_in_expression(&mut self, expression: &Expression) {
        match expression {
            Expression::Function(function) => self.visit_function_expression(function, &[], None),
            Expression::Call(call) => self.walk_nested_functions_in_call(call),
            Expression::Field(field) => self.walk_nested_functions_in_prefix(field.get_prefix()),
            Expression::Index(index) => {
                self.walk_nested_functions_in_prefix(index.get_prefix());
                self.walk_nested_functions_in_expression(index.get_index());
            }
            Expression::Binary(binary) => {
                self.walk_nested_functions_in_expression(binary.left());
                self.walk_nested_functions_in_expression(binary.right());
            }
            Expression::Unary(unary) => {
                self.walk_nested_functions_in_expression(unary.get_expression());
            }
            Expression::Parenthese(parenthese) => {
                self.walk_nested_functions_in_expression(parenthese.inner_expression());
            }
            Expression::TypeCast(cast) => {
                self.walk_nested_functions_in_expression(cast.get_expression());
            }
            Expression::TypeInstantiation(inst) => {
                self.walk_nested_functions_in_prefix(inst.get_prefix());
            }
            Expression::If(if_expr) => {
                self.walk_nested_functions_in_expression(if_expr.get_condition());
                self.walk_nested_functions_in_expression(if_expr.get_result());
                for branch in if_expr.iter_branches() {
                    self.walk_nested_functions_in_expression(branch.get_condition());
                    self.walk_nested_functions_in_expression(branch.get_result());
                }
                self.walk_nested_functions_in_expression(if_expr.get_else_result());
            }
            Expression::Table(table) => self.walk_nested_functions_in_table(table),
            Expression::InterpolatedString(string) => {
                for segment in string.iter_segments() {
                    if let InterpolationSegment::Value(value) = segment {
                        self.walk_nested_functions_in_expression(value.get_expression());
                    }
                }
            }
            Expression::False(_)
            | Expression::Identifier(_)
            | Expression::Nil(_)
            | Expression::Number(_)
            | Expression::String(_)
            | Expression::True(_)
            | Expression::VariableArguments(_) => {}
        }
    }

    fn walk_nested_functions_in_prefix(&mut self, prefix: &Prefix) {
        match prefix {
            Prefix::Call(call) => self.walk_nested_functions_in_call(call),
            Prefix::Field(field) => self.walk_nested_functions_in_prefix(field.get_prefix()),
            Prefix::Index(index) => {
                self.walk_nested_functions_in_prefix(index.get_prefix());
                self.walk_nested_functions_in_expression(index.get_index());
            }
            Prefix::Parenthese(parenthese) => {
                self.walk_nested_functions_in_expression(parenthese.inner_expression());
            }
            Prefix::TypeInstantiation(inst) => {
                self.walk_nested_functions_in_prefix(inst.get_prefix());
            }
            Prefix::Identifier(_) => {}
        }
    }

    fn walk_nested_functions_in_variable(&mut self, variable: &Variable) {
        match variable {
            Variable::Field(field) => self.walk_nested_functions_in_prefix(field.get_prefix()),
            Variable::Index(index) => {
                self.walk_nested_functions_in_prefix(index.get_prefix());
                self.walk_nested_functions_in_expression(index.get_index());
            }
            Variable::Identifier(_) => {}
        }
    }

    fn walk_nested_functions_in_table(&mut self, table: &TableExpression) {
        for entry in table.iter_entries() {
            match entry {
                TableEntry::Field(field) => {
                    self.walk_nested_functions_in_expression(field.get_value());
                }
                TableEntry::Index(index) => {
                    self.walk_nested_functions_in_expression(index.get_key());
                    self.walk_nested_functions_in_expression(index.get_value());
                }
                TableEntry::Value(value) => self.walk_nested_functions_in_expression(value),
            }
        }
    }

    fn walk_nested_functions_in_call(&mut self, call: &FunctionCall) {
        self.walk_nested_functions_in_prefix(call.get_prefix());
        let mut call_refs = Vec::new();
        collect_prefix_refs(call.get_prefix(), self.model, &mut call_refs);
        let prefix_text = render_prefix(call.get_prefix());
        let header_prefix = call.get_method().map_or(prefix_text.clone(), |method| {
            format!("{prefix_text}:{}", method.get_name())
        });
        match call.get_arguments() {
            Arguments::Tuple(tuple) => {
                for arg in tuple.iter_values() {
                    if let Expression::Function(function) = unwrap_expression(arg) {
                        self.visit_function_expression(function, &call_refs, Some(&header_prefix));
                    } else {
                        self.walk_nested_functions_in_expression(arg);
                    }
                }
            }
            Arguments::Table(table) => self.walk_nested_functions_in_table(table),
            Arguments::String(_) => {}
        }
    }

    fn visit_function_expression(
        &mut self,
        function: &FunctionExpression,
        context_refs: &[SymbolId],
        header_prefix: Option<&str>,
    ) {
        self.record_function_expression(function, context_refs, header_prefix);
        self.walk_nested_block(function.get_block());
    }

    fn record_function_expression(
        &mut self,
        function: &FunctionExpression,
        context_refs: &[SymbolId],
        header_prefix: Option<&str>,
    ) {
        let signature = render_function_signature(
            function.iter_parameters(),
            function.is_variadic(),
            function.get_variadic_type(),
            function.get_return_type(),
        );
        let header = match header_prefix {
            Some(prefix) => format!("{prefix}(function{signature})"),
            None => format!("function{signature}"),
        };
        for param in function.iter_parameters() {
            if let Some(symbol) = self.model.resolve_identifier(param.get_identifier()) {
                self.index.record_declaration(
                    self.model,
                    symbol,
                    header.clone(),
                    context_refs.to_vec(),
                );
            }
        }
    }
}

struct SignalScanner<'a> {
    model: &'a SemanticModel,
    index: &'a mut UsageIndex,
}

impl ImmutableProcessor for SignalScanner<'_> {
    fn process_function_call(&mut self, call: &FunctionCall) {
        if let Some((method, prefix)) = method_call_parts(call) {
            if let Some(id) = direct_identifier(prefix) {
                if let Some(symbol) = self.model.resolve_identifier(id) {
                    self.index
                        .record_method_call(symbol, method.get_name().clone());
                }
            }
        }
    }

    fn process_expression(&mut self, expression: &Expression) {
        if let Some((prefix, property)) = member_access(expression) {
            if let Some(id) = direct_identifier(prefix) {
                if let Some(symbol) = self.model.resolve_identifier(id) {
                    self.index.record_property_read(symbol, property);
                }
            }
        }
    }

    fn process_prefix(&mut self, prefix: &Prefix) {
        if let Some((inner, property)) = prefix_member_access(prefix) {
            if let Some(id) = direct_identifier(inner) {
                if let Some(symbol) = self.model.resolve_identifier(id) {
                    self.index.record_property_read(symbol, property);
                }
            }
        }
    }
}

fn expression_can_multi_return(expression: &Expression) -> bool {
    let mut current = expression;
    while let Expression::TypeCast(cast) = current {
        current = cast.get_expression();
    }
    matches!(
        current,
        Expression::Call(_) | Expression::VariableArguments(_)
    )
}

fn push_symbol_ref(identifier: &Identifier, model: &SemanticModel, refs: &mut Vec<SymbolId>) {
    let Some(symbol) = model.resolve_identifier(identifier) else {
        return;
    };
    if is_renamable_symbol(model, symbol) && !refs.contains(&symbol) {
        refs.push(symbol);
    }
}

fn collect_expression_refs(
    expression: &Expression,
    model: &SemanticModel,
    refs: &mut Vec<SymbolId>,
) {
    match expression {
        Expression::Function(_) => {}
        Expression::Identifier(identifier) => push_symbol_ref(identifier, model, refs),
        Expression::Call(call) => collect_call_refs(call, model, refs),
        Expression::Field(field) => collect_prefix_refs(field.get_prefix(), model, refs),
        Expression::Index(index) => {
            collect_prefix_refs(index.get_prefix(), model, refs);
            collect_expression_refs(index.get_index(), model, refs);
        }
        Expression::Binary(binary) => {
            collect_expression_refs(binary.left(), model, refs);
            collect_expression_refs(binary.right(), model, refs);
        }
        Expression::Unary(unary) => collect_expression_refs(unary.get_expression(), model, refs),
        Expression::Parenthese(parenthese) => {
            collect_expression_refs(parenthese.inner_expression(), model, refs);
        }
        Expression::TypeCast(cast) => collect_expression_refs(cast.get_expression(), model, refs),
        Expression::TypeInstantiation(inst) => collect_prefix_refs(inst.get_prefix(), model, refs),
        Expression::If(if_expr) => {
            collect_expression_refs(if_expr.get_condition(), model, refs);
            collect_expression_refs(if_expr.get_result(), model, refs);
            for branch in if_expr.iter_branches() {
                collect_expression_refs(branch.get_condition(), model, refs);
                collect_expression_refs(branch.get_result(), model, refs);
            }
            collect_expression_refs(if_expr.get_else_result(), model, refs);
        }
        Expression::Table(table) => collect_table_refs(table, model, refs),
        Expression::InterpolatedString(string) => {
            for segment in string.iter_segments() {
                if let InterpolationSegment::Value(value) = segment {
                    collect_expression_refs(value.get_expression(), model, refs);
                }
            }
        }
        Expression::False(_)
        | Expression::Nil(_)
        | Expression::Number(_)
        | Expression::String(_)
        | Expression::True(_)
        | Expression::VariableArguments(_) => {}
    }
}

fn collect_variable_refs(variable: &Variable, model: &SemanticModel, refs: &mut Vec<SymbolId>) {
    match variable {
        Variable::Identifier(identifier) => push_symbol_ref(identifier, model, refs),
        Variable::Field(field) => collect_prefix_refs(field.get_prefix(), model, refs),
        Variable::Index(index) => {
            collect_prefix_refs(index.get_prefix(), model, refs);
            collect_expression_refs(index.get_index(), model, refs);
        }
    }
}

fn collect_prefix_refs(prefix: &Prefix, model: &SemanticModel, refs: &mut Vec<SymbolId>) {
    match prefix {
        Prefix::Identifier(identifier) => push_symbol_ref(identifier, model, refs),
        Prefix::Call(call) => collect_call_refs(call, model, refs),
        Prefix::Field(field) => collect_prefix_refs(field.get_prefix(), model, refs),
        Prefix::Index(index) => {
            collect_prefix_refs(index.get_prefix(), model, refs);
            collect_expression_refs(index.get_index(), model, refs);
        }
        Prefix::Parenthese(parenthese) => {
            collect_expression_refs(parenthese.inner_expression(), model, refs);
        }
        Prefix::TypeInstantiation(inst) => collect_prefix_refs(inst.get_prefix(), model, refs),
    }
}

fn collect_table_refs(table: &TableExpression, model: &SemanticModel, refs: &mut Vec<SymbolId>) {
    for entry in table.iter_entries() {
        match entry {
            TableEntry::Field(field) => collect_expression_refs(field.get_value(), model, refs),
            TableEntry::Index(index) => {
                collect_expression_refs(index.get_key(), model, refs);
                collect_expression_refs(index.get_value(), model, refs);
            }
            TableEntry::Value(value) => collect_expression_refs(value, model, refs),
        }
    }
}

fn collect_call_refs(call: &FunctionCall, model: &SemanticModel, refs: &mut Vec<SymbolId>) {
    collect_prefix_refs(call.get_prefix(), model, refs);
    match call.get_arguments() {
        Arguments::Tuple(tuple) => {
            for arg in tuple.iter_values() {
                collect_expression_refs(arg, model, refs);
            }
        }
        Arguments::Table(table) => collect_table_refs(table, model, refs),
        Arguments::String(_) => {}
    }
}

fn render_typed_identifier(variable: &TypedIdentifier) -> String {
    let mut out = variable.get_identifier().get_name().clone();
    if let Some(attribute) = variable.get_attribute() {
        out.push_str(" <");
        out.push_str(attribute);
        out.push('>');
    }
    if let Some(r#type) = variable.get_type() {
        out.push_str(": ");
        out.push_str(&render_type(r#type));
    }
    out
}

fn render_function_signature<'a>(
    params: impl Iterator<Item = &'a TypedIdentifier>,
    is_variadic: bool,
    variadic_type: Option<&FunctionVariadicType>,
    return_type: Option<&FunctionReturnType>,
) -> String {
    let mut parts: Vec<String> = params.map(render_typed_identifier).collect();
    if is_variadic {
        let variadic = match variadic_type {
            Some(r#type) => format!("...: {}", render_variadic_type(r#type)),
            None => "...".to_owned(),
        };
        parts.push(variadic);
    }
    let mut signature = format!("({})", parts.join(", "));
    if let Some(ret) = return_type {
        signature.push_str(": ");
        signature.push_str(&render_return_type(ret));
    }
    signature
}

fn render_type(r#type: &Type) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_type(r#type);
    compact_snippet(&generator.into_string())
}

fn render_return_type(return_type: &FunctionReturnType) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_function_return_type(return_type);
    compact_snippet(&generator.into_string())
}

fn render_variadic_type(variadic_type: &FunctionVariadicType) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_function_variadic_type(variadic_type);
    compact_snippet(&generator.into_string())
}

fn render_statement(statement: &Statement) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_statement(statement);
    compact_snippet(&generator.into_string())
}

fn render_last_statement(last: &LastStatement) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_last_statement(last);
    compact_snippet(&generator.into_string())
}

fn render_expression(expression: &Expression) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_expression(expression);
    compact_snippet(&generator.into_string())
}

fn render_prefix(prefix: &Prefix) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_prefix(prefix);
    compact_snippet(&generator.into_string())
}

fn compact_snippet(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn build_snippet(
    upstream: &[String],
    declaration: &str,
    forward: &[String],
    max_chars: usize,
) -> String {
    let mut lines = Vec::new();
    for line in upstream {
        lines.push(line.as_str());
    }
    if !declaration.is_empty() {
        lines.push(declaration);
    }
    for line in forward {
        lines.push(line.as_str());
    }
    let mut out = String::new();
    for line in lines {
        let separator = usize::from(!out.is_empty());
        if out.len() + separator + line.len() > max_chars {
            if out.is_empty() && max_chars > 0 {
                let mut end = max_chars.min(line.len());
                while end > 0 && !line.is_char_boundary(end) {
                    end -= 1;
                }
                out.push_str(&line[..end]);
            }
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn named(model: &SemanticModel, name: &str) -> SymbolId {
        model
            .symbols
            .iter()
            .find(|symbol| symbol.name == name)
            .unwrap_or_else(|| panic!("no symbol named `{name}`"))
            .id
    }

    #[test]
    fn context_extractor_collects_upstream_declaration_forward_uses_and_budget() {
        let code = r#"
            local v0 = script.Parent.Parent
            local v1 = v0.Configuration
            local v2 = v1:FindFirstChild("Title")
            v1:SetAttribute("Ready", true)
            if v1.Visible then
                print(v1.Name)
            end
            return { PanelConfig = v1 }
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let v1 = named(&model, "v1");

        let ctx = extract_symbol_context(&block, &model, v1, &SymbolContextOptions::default())
            .expect("context extraction must succeed");
        assert_eq!(ctx.symbol, v1);
        assert_eq!(ctx.current_name, "v1");
        assert!(ctx.declaration.contains("local v1 = v0.Configuration"));
        assert_eq!(ctx.upstream_definitions.len(), 1);
        assert!(ctx.upstream_definitions[0].contains("local v0 = script.Parent.Parent"));
        assert!(ctx.method_calls.contains(&"FindFirstChild".to_owned()));
        assert!(ctx.method_calls.contains(&"SetAttribute".to_owned()));
        assert!(ctx.property_reads.contains(&"Visible".to_owned()));
        assert!(ctx.property_reads.contains(&"Name".to_owned()));
        assert_eq!(ctx.export_fields, vec!["PanelConfig".to_owned()]);
        assert!(!ctx.forward_usages.is_empty());
        assert!(ctx.snippet.contains("local v0 = script.Parent.Parent"));
        assert!(ctx.snippet.contains("local v1 = v0.Configuration"));

        let tight = SymbolContextOptions {
            max_upstream_defs: 1,
            max_forward_uses: 1,
            max_chars: 40,
        };
        let trimmed = extract_symbol_context(&block, &model, v1, &tight)
            .expect("tight context extraction must succeed");
        assert!(trimmed.snippet.len() <= 40, "`{}`", trimmed.snippet);
        assert_eq!(trimmed.forward_usages.len(), 1);

        let err = extract_symbol_context(
            &block,
            &model,
            SymbolId(9_999),
            &SymbolContextOptions::default(),
        )
        .expect_err("unknown symbol must fail");
        assert_eq!(err, HeuristicError::UnknownSymbol);
    }

    #[test]
    fn usage_index_covers_control_flow_functions_and_module_exports() {
        let code = r#"
            local M = {}
            local v0 = script
            local v1 = {}
            local function helper(x)
                local count = 0
                count += x
                for i = 1, count, 1 do
                    while i > 0 do
                        do
                            repeat
                                i -= 1
                            until i == 0
                        end
                    end
                end
                return count
            end
            function M.run(item)
                for _, entry in ipairs(item) do
                    print(entry)
                end
            end
            local cb = function(arg)
                return arg
            end
            local handlers = { onEvent = function(ev) return ev end }
            M.Runner = v0
            M["SettingsStore"] = v1
            M.Helper = helper
            M.OnSubmit = cb
            M.Handlers = handlers
            return M
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let index = UsageIndex::build(&block, &model);
        let options = HeuristicOptions::default();

        assert_eq!(
            index.inferred_export_name(named(&model, "v0"), &model, &options),
            None
        );
        assert_eq!(
            index.inferred_export_name(named(&model, "v1"), &model, &options),
            None
        );
        assert_eq!(
            index
                .inferred_export_name(named(&model, "helper"), &model, &options)
                .as_deref(),
            Some("helper")
        );
        assert_eq!(
            index
                .inferred_export_name(named(&model, "cb"), &model, &options)
                .as_deref(),
            Some("onSubmit")
        );
        let v0_ctx = index.extract_context(
            &model,
            named(&model, "v0"),
            &SymbolContextOptions::default(),
        );
        assert_eq!(v0_ctx.export_fields, vec!["Runner".to_owned()]);

        let item = named(&model, "item");
        let item_ctx = index.extract_context(&model, item, &SymbolContextOptions::default());
        assert!(item_ctx.declaration.contains("function M.run(item)"));
        assert!(!item_ctx.forward_usages.is_empty());

        let count = named(&model, "count");
        let count_ctx = index.extract_context(&model, count, &SymbolContextOptions::default());
        assert!(count_ctx
            .forward_usages
            .iter()
            .any(|line| line.contains("for i =")));
    }

    #[test]
    fn conflicting_generic_or_reserved_module_exports_fail_closed() {
        assert!(GENERIC_EXPORT_NAMES
            .windows(2)
            .all(|pair| pair[0] < pair[1]));

        let code = r#"
            local function a() end
            local function b() end
            local function c() end
            local function d() end
            local function e() end
            local function f() end
            local function g() end
            local function h() end
            local function i() end
            local function j() end
            local function k() end
            local function l() end
            local tbl = {}
            return {
                FirstName = a,
                SecondName = a,
                Parent = b,
                _Internal = c,
                Table = d,
                ["Default"] = e,
                Print = f,
                Error = g,
                Assert = h,
                Load = i,
                System = j,
                Story = k,
                CallBack = l,
                DataType = tbl,
                Game = a,
            }
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let index = UsageIndex::build(&block, &model);
        let options = HeuristicOptions::default();
        for name in [
            "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "tbl",
        ] {
            assert_eq!(
                index.inferred_export_name(named(&model, name), &model, &options),
                None,
                "export for `{name}` must fail closed"
            );
        }

        for descriptor in [
            "local function fn() end\nreturn { System = fn, event = \"Heartbeat\" }",
            "local function fn() end\nreturn { HandleClick = fn, controls = {} }",
            "local M = {}\nlocal function fn() end\nif cond then M.HandleClick = fn end\nreturn M",
            "local M = {}\nfunction init()\n    local function fn() end\n    M.LastSpawned = fn\nend\nreturn M",
            "local function fn() end\nreturn { [key] = fn, HandleClick = fn }",
            "local function fn() end\nreturn { fn, HandleClick = fn }",
        ] {
            let (block, model) = analyze_luau_with_tokens(descriptor);
            let index = UsageIndex::build(&block, &model);
            assert_eq!(
                index.inferred_export_name(named(&model, "fn"), &model, &options),
                None,
                "`{descriptor}` must fail closed"
            );
        }
    }

    #[test]
    fn traverses_nested_functions_across_all_expression_forms_without_leaking_closure_refs() {
        let code = r#"
            local enabled = true
            local signal = makeSignal()
            local helper = makeHelper()
            local tbl = {}
            local a = (function()
                local insideIife = script.Parent
                return insideIife
            end)()
            local b = helper(function(prefixParam)
                return prefixParam
            end).field
            local c = if enabled then signal.Event:Connect(function(ifParam)
                return ifParam
            end) elseif not enabled then (function(elseIfParam)
                return elseIfParam
            end) else (function(elseParam)
                return elseParam
            end)
            handler {
                onEvent = function(tableCallParam)
                    return tableCallParam
                end,
                [helper(function(keyParam)
                    return keyParam
                end)] = helper "tag",
                value = signal,
            }
            for idx = 1, helper(function(boundParam)
                return boundParam
            end), helper(function(stepParam)
                return stepParam
            end) do
                tbl[helper(function(lhsParam)
                    return lhsParam
                end)] = idx
                tbl[helper(function(compParam)
                    return compParam
                end)] += 1
            end
            local conn = signal.Event:Connect(function(cbArg)
                local innerLocal = 1
                return cbArg, innerLocal
            end)
            local interp = `text {helper(function(interpParam)
                return interpParam
            end)}`
            local inst = helper<<number>>(function(instParam)
                return instParam
            end)
            local instRef = helper<<number>>
            local neg = -(helper(function(unaryParam)
                return unaryParam
            end) :: number)
            return a, b, c, conn, interp, inst, instRef, neg
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let index = UsageIndex::build(&block, &model);
        let opts = SymbolContextOptions::default();

        for name in [
            "insideIife",
            "prefixParam",
            "ifParam",
            "elseIfParam",
            "elseParam",
            "tableCallParam",
            "keyParam",
            "boundParam",
            "stepParam",
            "lhsParam",
            "compParam",
            "cbArg",
            "innerLocal",
            "interpParam",
            "instParam",
            "unaryParam",
        ] {
            let sym = named(&model, name);
            assert!(
                index.declaration_order().contains(&sym),
                "`{name}` must appear in declaration_order"
            );
            let ctx = index.extract_context(&model, sym, &opts);
            assert!(
                !ctx.declaration.is_empty(),
                "`{name}` must have a non-empty declaration"
            );
        }

        let if_param_ctx = index.extract_context(&model, named(&model, "ifParam"), &opts);
        assert!(
            if_param_ctx
                .declaration
                .contains("signal.Event:Connect(function(ifParam))"),
            "{}",
            if_param_ctx.declaration
        );
        assert!(index
            .declaration_refs(named(&model, "ifParam"))
            .contains(&named(&model, "signal")));

        let cb_arg_ctx = index.extract_context(&model, named(&model, "cbArg"), &opts);
        assert!(
            cb_arg_ctx
                .declaration
                .contains("signal.Event:Connect(function(cbArg))"),
            "{}",
            cb_arg_ctx.declaration
        );
        assert!(index
            .declaration_refs(named(&model, "cbArg"))
            .contains(&named(&model, "signal")));

        let conn_refs = index.declaration_refs(named(&model, "conn"));
        assert_eq!(conn_refs, &[named(&model, "signal")]);

        let signal_ctx = index.extract_context(&model, named(&model, "signal"), &opts);
        assert!(
            signal_ctx
                .forward_usages
                .iter()
                .any(|line| line.contains("handler")),
            "{:?}",
            signal_ctx.forward_usages
        );
    }

    #[test]
    fn preserves_multi_return_rhs_and_luau_type_annotations() {
        let code = r#"
            local function loadConfig(seed: number, ...: string): boolean
                return seed > 0
            end
            local ok, result = pcall(loadConfig)
            local first, second = (loadConfig(1))
            local literalA, literalB = 1
            local target: Model = nil
            local M = {}
            function M:apply(hit: BasePart, ...): Model
                local a, b = ...
                for idx: number = 1, 3 do
                    for key: string, item: Instance in pairs(M) do
                        print(a, b, idx, key, item, hit)
                    end
                end
                return target
            end
            M.Changed:Connect(function(delta: number): ()
                print(delta)
            end)
            return ok, result, first, second, literalA, literalB, target, M
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let index = UsageIndex::build(&block, &model);
        let opts = SymbolContextOptions::default();

        let load_config = named(&model, "loadConfig");
        let ok_ctx = index.extract_context(&model, named(&model, "ok"), &opts);
        let result_ctx = index.extract_context(&model, named(&model, "result"), &opts);
        assert_eq!(ok_ctx.declaration, "local ok, result = pcall(loadConfig)");
        assert_eq!(
            result_ctx.declaration,
            "local ok, result = pcall(loadConfig)"
        );
        assert_eq!(
            index.declaration_refs(named(&model, "result")),
            &[load_config]
        );
        let expected_sig = "local function loadConfig(seed: number, ...: string): boolean";
        assert!(
            result_ctx
                .upstream_definitions
                .iter()
                .any(|line| line.contains(expected_sig)),
            "{:?}",
            result_ctx.upstream_definitions
        );

        let second_ctx = index.extract_context(&model, named(&model, "second"), &opts);
        assert_eq!(second_ctx.declaration, "local second");
        assert!(index.declaration_refs(named(&model, "second")).is_empty());

        let literal_b_ctx = index.extract_context(&model, named(&model, "literalB"), &opts);
        assert_eq!(literal_b_ctx.declaration, "local literalB");
        assert!(index.declaration_refs(named(&model, "literalB")).is_empty());

        let target_ctx = index.extract_context(&model, named(&model, "target"), &opts);
        assert_eq!(target_ctx.declaration, "local target: Model = nil");

        let hit_ctx = index.extract_context(&model, named(&model, "hit"), &opts);
        assert_eq!(
            hit_ctx.declaration,
            "function M:apply(hit: BasePart, ...): Model"
        );

        let vararg_b_ctx = index.extract_context(&model, named(&model, "b"), &opts);
        assert_eq!(vararg_b_ctx.declaration, "local a, b = ...");

        let idx_ctx = index.extract_context(&model, named(&model, "idx"), &opts);
        assert_eq!(idx_ctx.declaration, "for idx: number = 1, 3 do");

        let item_ctx = index.extract_context(&model, named(&model, "item"), &opts);
        assert_eq!(
            item_ctx.declaration,
            "for key: string, item: Instance in pairs(M) do"
        );

        let delta_ctx = index.extract_context(&model, named(&model, "delta"), &opts);
        assert_eq!(
            delta_ctx.declaration,
            "M.Changed:Connect(function(delta: number): ())"
        );

        let (lua54_block, lua54_model) = crate::Parser::default()
            .lua54()
            .parse_analyzed("local limit <const> = 10\nreturn limit")
            .expect("valid Lua 5.4 const local");
        let limit = named(&lua54_model, "limit");
        let limit_ctx = extract_symbol_context(&lua54_block, &lua54_model, limit, &opts)
            .expect("context extraction must succeed");
        assert_eq!(limit_ctx.declaration, "local limit <const> = 10");
    }
}
