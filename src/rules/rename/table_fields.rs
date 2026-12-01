//! Renaming of keys on confined local tables.
//!
//! [`rename_table_fields`] renames every statically visible field of every
//! *confined* local table (see [`EscapeAnalysis`](crate::semantic::EscapeAnalysis))
//! to a short generated identifier, independently for each table. A table is
//! eligible only when it never escapes, is never captured or reassigned, has no
//! dynamic reads or writes, and its constructor has no computed index key.
//! Those restrictions make the field namespace private to the table, so changing
//! its spelling cannot be observed by other code.
//!
//! Only keys directly owned by the table are rewritten:
//!
//! * constructor entries (`field = value` and static string entries such as
//!   `["field"] = value`),
//! * direct field reads, writes and calls (`t.field`, `(t).field`,
//!   `((t)).field`, `t.field = value`, `t.field += value`, `t.field()`),
//! * direct static string indexes (`t["field"]`, `t["field"] += value`),
//! * function statement names (`function t.field()` and `function t:method()`).
//!
//! Nested accesses are not flattened: in `t.nested.inner` only `nested` belongs
//! to `t`; `inner` belongs to the value stored in `t.nested`. Likewise, in
//! `function t.nested.inner()` only `nested` is rewritten.
//!
//! Automatic renaming only considers static keys that are valid Lua
//! identifiers. Static string keys that are not valid identifiers (for example
//! `["foo-bar"]` or `["1"]`) are left untouched and remain reserved, so a
//! generated name can never collide with them. [`rename_table_field`] can
//! target such a key explicitly by passing its exact string value.
//!
//! The targeted APIs validate every identifier in the block against the
//! semantic model before mutating the AST. A stale or mismatched model is
//! rejected with [`RenameTableFieldError::UnresolvedIdentifier`] instead of
//! changing only part of the tree.

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::nodes::{
    is_valid_identifier, Block, Expression, FieldExpression, FunctionAssignment,
    FunctionExpression, FunctionName, FunctionStatement, GenericForStatement, Identifier,
    IndexExpression, NumericForStatement, Prefix, StringExpression, TableEntry, TypeField,
    TypeFunctionStatement, TypedIdentifier, VariableAssignment,
};
use crate::process::{DefaultVisitor, Evaluator, NodeProcessor, NodeVisitor};
use crate::semantic::{
    classify_table_key, EscapeAnalysis, SemanticModel, SymbolId, SymbolKind, TableKeyKind,
};
use crate::utils::Permutator;

/// Options controlling table-field renaming.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableFieldRenameOptions {
    /// Additional names that generated field identifiers must avoid on every
    /// table.
    pub reserved_names: Vec<String>,
}

/// An error produced while renaming every field of all confined tables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameTableFieldsError {
    /// The tree does not match the model: an identifier is unbound.
    UnresolvedIdentifier {
        /// The unbound identifier.
        name: String,
    },
}

impl RenameTableFieldsError {
    /// Returns a stable machine readable code for this error.
    pub fn code(&self) -> &'static str {
        match self {
            RenameTableFieldsError::UnresolvedIdentifier { .. } => {
                "rename-table-fields/unresolved-identifier"
            }
        }
    }
}

impl fmt::Display for RenameTableFieldsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameTableFieldsError::UnresolvedIdentifier { name } => {
                write!(f, "identifier `{name}` is not bound in the semantic model")
            }
        }
    }
}

impl std::error::Error for RenameTableFieldsError {}

/// An error produced while renaming one field of one table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameTableFieldError {
    /// The requested name is not a valid Lua identifier.
    UnsupportedIdentifier {
        /// The requested name.
        name: String,
    },
    /// The symbol is not part of the semantic model.
    UnknownSymbol,
    /// The symbol was synthesized by analysis and has no declaration.
    ImplicitSymbol,
    /// The symbol is not a confined local table whose keys can be renamed
    /// independently.
    NotConfinedTable,
    /// The field does not occur statically on the table.
    MissingField {
        /// The requested field.
        field: String,
    },
    /// The requested name is already a key on the table or is reserved by the
    /// caller.
    Conflict {
        /// The conflicting name.
        name: String,
    },
    /// The tree does not match the model: an identifier is unbound.
    UnresolvedIdentifier {
        /// The unbound identifier.
        name: String,
    },
}

impl RenameTableFieldError {
    /// Returns a stable machine readable code for this error.
    pub fn code(&self) -> &'static str {
        match self {
            RenameTableFieldError::UnsupportedIdentifier { .. } => {
                "rename-table-field/unsupported-identifier"
            }
            RenameTableFieldError::UnknownSymbol => "rename-table-field/unknown-symbol",
            RenameTableFieldError::ImplicitSymbol => "rename-table-field/implicit-symbol",
            RenameTableFieldError::NotConfinedTable => "rename-table-field/not-confined-table",
            RenameTableFieldError::MissingField { .. } => "rename-table-field/missing-field",
            RenameTableFieldError::Conflict { .. } => "rename-table-field/conflict",
            RenameTableFieldError::UnresolvedIdentifier { .. } => {
                "rename-table-field/unresolved-identifier"
            }
        }
    }
}

impl fmt::Display for RenameTableFieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameTableFieldError::UnsupportedIdentifier { name } => {
                write!(f, "`{name}` is not a valid identifier")
            }
            RenameTableFieldError::UnknownSymbol => write!(f, "the symbol is not in the model"),
            RenameTableFieldError::ImplicitSymbol => {
                write!(f, "the symbol has no declaration to rename")
            }
            RenameTableFieldError::NotConfinedTable => {
                write!(f, "the symbol is not a confined local table")
            }
            RenameTableFieldError::MissingField { field } => {
                write!(f, "the table has no static field named `{field}`")
            }
            RenameTableFieldError::Conflict { name } => write!(
                f,
                "renaming to `{name}` would conflict with an existing table key"
            ),
            RenameTableFieldError::UnresolvedIdentifier { name } => {
                write!(f, "identifier `{name}` is not bound in the semantic model")
            }
        }
    }
}

impl std::error::Error for RenameTableFieldError {}

type FieldRenames = HashMap<SymbolId, HashMap<String, String>>;
type CharPermutator = Permutator<std::str::Chars<'static>>;

const IDENTIFIER_CHARACTERS: &str =
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_0123456789";

/// Renames every statically visible field of every confined local table to a
/// short generated identifier.
///
/// The returned count is the number of distinct `(table, field)` bindings
/// rewritten. Each table allocates names independently, starting with `a`, `b`,
/// and so on, and reserves every key that occurs on that table as well as the
/// caller's [`TableFieldRenameOptions::reserved_names`].
///
/// Static keys that are not valid Lua identifiers are left unchanged and remain
/// reserved. Use [`rename_table_field`] to target one explicitly.
///
/// The pass validates every identifier in `block` before mutating it. A stale
/// model is rejected with [`RenameTableFieldsError::UnresolvedIdentifier`] and
/// leaves the AST untouched.
pub fn rename_table_fields(
    block: &mut Block,
    model: &SemanticModel,
) -> Result<usize, RenameTableFieldsError> {
    rename_table_fields_with_options(block, model, &TableFieldRenameOptions::default())
}

/// Like [`rename_table_fields`], with explicit options.
pub fn rename_table_fields_with_options(
    block: &mut Block,
    model: &SemanticModel,
    options: &TableFieldRenameOptions,
) -> Result<usize, RenameTableFieldsError> {
    validate_identifiers(block, model)?;

    let analysis = EscapeAnalysis::analyze(block, model);
    let facts = collect_table_facts(block, model);

    let mut renames = FieldRenames::new();
    for symbol in &model.symbols {
        let Some(table) = facts.get(&symbol.id) else {
            continue;
        };
        if !is_eligible_table(model, &analysis, symbol.id, table) {
            continue;
        }
        let field_renames = generate_field_names(table, options);
        if !field_renames.is_empty() {
            renames.insert(symbol.id, field_renames);
        }
    }

    let renamed = renames.values().map(HashMap::len).sum();
    if renamed == 0 {
        return Ok(0);
    }

    apply_field_renames(block, model, &renames);
    Ok(renamed)
}

/// Renames one static field of a confined local table.
///
/// The rename is rejected before any mutation when the requested name is
/// invalid, the symbol is unknown or implicit, the tree does not match the
/// model, the table is not confined, the field does not occur statically, or
/// the target name is already a key on the table (or reserved by the caller).
pub fn rename_table_field(
    block: &mut Block,
    model: &SemanticModel,
    table: SymbolId,
    field: &str,
    new_name: &str,
) -> Result<(), RenameTableFieldError> {
    rename_table_field_with_options(
        block,
        model,
        table,
        field,
        new_name,
        &TableFieldRenameOptions::default(),
    )
}

/// Like [`rename_table_field`], with explicit options.
pub fn rename_table_field_with_options(
    block: &mut Block,
    model: &SemanticModel,
    table: SymbolId,
    field: &str,
    new_name: &str,
    options: &TableFieldRenameOptions,
) -> Result<(), RenameTableFieldError> {
    if !is_valid_identifier(new_name) {
        return Err(RenameTableFieldError::UnsupportedIdentifier {
            name: new_name.to_owned(),
        });
    }
    if model.symbols.get(table.index()).map(|symbol| symbol.id) != Some(table) {
        return Err(RenameTableFieldError::UnknownSymbol);
    }
    if model.symbol(table).is_implicit() {
        return Err(RenameTableFieldError::ImplicitSymbol);
    }

    validate_identifiers(block, model).map_err(|error| match error {
        RenameTableFieldsError::UnresolvedIdentifier { name } => {
            RenameTableFieldError::UnresolvedIdentifier { name }
        }
    })?;

    let analysis = EscapeAnalysis::analyze(block, model);
    let facts = collect_table_facts(block, model);
    let Some(table_facts) = facts.get(&table) else {
        return Err(RenameTableFieldError::NotConfinedTable);
    };
    if !is_eligible_table(model, &analysis, table, table_facts) {
        return Err(RenameTableFieldError::NotConfinedTable);
    }
    if !table_facts.field_set.contains(field) {
        return Err(RenameTableFieldError::MissingField {
            field: field.to_owned(),
        });
    }
    if table_facts.field_set.contains(new_name)
        || options
            .reserved_names
            .iter()
            .any(|reserved| reserved == new_name)
    {
        return Err(RenameTableFieldError::Conflict {
            name: new_name.to_owned(),
        });
    }

    let mut field_renames = HashMap::new();
    field_renames.insert(field.to_owned(), new_name.to_owned());
    let mut renames = FieldRenames::new();
    renames.insert(table, field_renames);
    apply_field_renames(block, model, &renames);
    Ok(())
}

#[derive(Default)]
struct TableFacts {
    constructor_seen: bool,
    has_computed_key: bool,
    fields: Vec<String>,
    field_set: HashSet<String>,
}

impl TableFacts {
    fn add_field(&mut self, field: &str) {
        let field = field.to_owned();
        if self.field_set.insert(field.clone()) {
            self.fields.push(field);
        }
    }
}

fn is_eligible_table(
    model: &SemanticModel,
    analysis: &EscapeAnalysis,
    symbol: SymbolId,
    facts: &TableFacts,
) -> bool {
    facts.constructor_seen
        && !facts.has_computed_key
        && !analysis.has_computed_constructor_key(symbol)
        && !analysis.has_dynamic_read(symbol)
        && !analysis.has_dynamic_write(symbol)
        && analysis.is_confined_table(model, symbol)
        && model.symbol(symbol).kind != SymbolKind::Global
        && !model.symbol(symbol).is_implicit()
}

fn generate_field_names(
    table: &TableFacts,
    options: &TableFieldRenameOptions,
) -> HashMap<String, String> {
    let mut reserved: HashSet<String> = table.field_set.iter().cloned().collect();
    reserved.extend(options.reserved_names.iter().cloned());

    let mut permutator = identifier_permutator();
    let mut renames = HashMap::new();
    for field in &table.fields {
        if !is_valid_identifier(field) {
            continue;
        }
        let new_name = loop {
            let candidate = permutator
                .next()
                .expect("the identifier permutator always yields names");
            if is_valid_identifier(&candidate) && !reserved.contains(&candidate) {
                reserved.insert(candidate.clone());
                break candidate;
            }
        };
        renames.insert(field.clone(), new_name);
    }
    renames
}

fn identifier_permutator() -> CharPermutator {
    Permutator::new(IDENTIFIER_CHARACTERS.chars())
}

fn collect_table_facts(block: &mut Block, model: &SemanticModel) -> HashMap<SymbolId, TableFacts> {
    let mut collector = TableFactCollector {
        model,
        evaluator: Evaluator::for_dialect(model.dialect()),
        tables: HashMap::new(),
    };
    DefaultVisitor::visit_block(block, &mut collector);
    collector.tables
}

struct TableFactCollector<'a> {
    model: &'a SemanticModel,
    evaluator: Evaluator,
    tables: HashMap<SymbolId, TableFacts>,
}

impl TableFactCollector<'_> {
    fn table(&mut self, symbol: SymbolId) -> &mut TableFacts {
        self.tables.entry(symbol).or_default()
    }

    fn record_field(&mut self, prefix: &Prefix, name: &str) {
        let Some(symbol) = prefix_table_symbol(self.model, prefix) else {
            return;
        };
        self.table(symbol).add_field(name);
    }
}

impl NodeProcessor for TableFactCollector<'_> {
    fn process_local_assign_statement(&mut self, assignment: &mut VariableAssignment) {
        let symbols: Vec<_> = assignment
            .iter_variables()
            .map(|variable| self.model.resolve_identifier(variable.get_identifier()))
            .collect();

        for (symbol, value) in symbols.into_iter().zip(assignment.iter_values()) {
            let Some(symbol) = symbol else {
                continue;
            };
            let Expression::Table(table) = value else {
                continue;
            };

            let evaluator = &self.evaluator;
            let facts = self.tables.entry(symbol).or_default();
            facts.constructor_seen = true;
            for entry in table.iter_entries() {
                match entry {
                    TableEntry::Field(entry) => facts.add_field(entry.get_field().get_name()),
                    TableEntry::Index(entry) => {
                        match classify_table_key(evaluator, entry.get_key()) {
                            TableKeyKind::String(field) => facts.add_field(&field),
                            TableKeyKind::Disjoint => {}
                            TableKeyKind::Dynamic => facts.has_computed_key = true,
                        }
                    }
                    TableEntry::Value(_) => {}
                }
            }
        }
    }

    fn process_field_expression(&mut self, field: &mut FieldExpression) {
        self.record_field(field.get_prefix(), field.get_field().get_name());
    }

    fn process_index_expression(&mut self, index: &mut IndexExpression) {
        let Some(field) = static_string(&self.evaluator, index.get_index()) else {
            return;
        };
        self.record_field(index.get_prefix(), &field);
    }

    fn process_function_statement(&mut self, function: &mut FunctionStatement) {
        let Some((symbol, field)) = direct_function_field(self.model, function.get_name()) else {
            return;
        };
        self.table(symbol).add_field(field);
    }
}

fn direct_function_field<'a>(
    model: &SemanticModel,
    name: &'a FunctionName,
) -> Option<(SymbolId, &'a str)> {
    let symbol = model.resolve_identifier(name.get_name())?;
    let field = name
        .get_field_names()
        .first()
        .or_else(|| name.get_method())?;
    Some((symbol, field.get_name()))
}

fn prefix_table_symbol(model: &SemanticModel, prefix: &Prefix) -> Option<SymbolId> {
    match prefix {
        Prefix::Identifier(identifier) => model.resolve_identifier(identifier),
        Prefix::Parenthese(parenthese) => {
            expression_table_symbol(model, parenthese.inner_expression())
        }
        Prefix::TypeInstantiation(instantiation) => {
            prefix_table_symbol(model, instantiation.get_prefix())
        }
        Prefix::Field(_) | Prefix::Index(_) | Prefix::Call(_) => None,
    }
}

fn expression_table_symbol(model: &SemanticModel, expression: &Expression) -> Option<SymbolId> {
    match expression {
        Expression::Identifier(identifier) => model.resolve_identifier(identifier),
        Expression::Parenthese(parenthese) => {
            expression_table_symbol(model, parenthese.inner_expression())
        }
        _ => None,
    }
}

fn static_string(evaluator: &Evaluator, expression: &Expression) -> Option<String> {
    match classify_table_key(evaluator, expression) {
        TableKeyKind::String(field) => Some(field),
        TableKeyKind::Disjoint | TableKeyKind::Dynamic => None,
    }
}

fn set_static_string_key(key: &mut Expression, new_name: String) {
    if let Expression::String(string) = key {
        string.set_value(new_name);
    } else {
        *key = StringExpression::from_value(new_name).into();
    }
}

fn apply_field_renames(block: &mut Block, model: &SemanticModel, renames: &FieldRenames) {
    let mut renamer = FieldRenamer {
        model,
        evaluator: Evaluator::for_dialect(model.dialect()),
        renames,
    };
    DefaultVisitor::visit_block(block, &mut renamer);
}

struct FieldRenamer<'a> {
    model: &'a SemanticModel,
    evaluator: Evaluator,
    renames: &'a FieldRenames,
}

impl FieldRenamer<'_> {
    fn renamed_field(&self, symbol: SymbolId, field: &str) -> Option<String> {
        self.renames.get(&symbol)?.get(field).cloned()
    }

    fn rename_constructor(&self, assignment: &mut VariableAssignment) {
        let symbols: Vec<_> = assignment
            .iter_variables()
            .map(|variable| self.model.resolve_identifier(variable.get_identifier()))
            .collect();

        for (symbol, value) in symbols.into_iter().zip(assignment.iter_mut_values()) {
            let Some(symbol) = symbol else {
                continue;
            };
            let Some(fields) = self.renames.get(&symbol) else {
                continue;
            };
            let Expression::Table(table) = value else {
                continue;
            };

            for entry in table.iter_mut_entries() {
                match entry {
                    TableEntry::Field(entry) => {
                        let Some(new_name) = fields.get(entry.get_field().get_name()).cloned()
                        else {
                            continue;
                        };
                        entry.mutate_field().set_name(new_name);
                    }
                    TableEntry::Index(entry) => {
                        let Some(field) = static_string(&self.evaluator, entry.get_key()) else {
                            continue;
                        };
                        let Some(new_name) = fields.get(&field).cloned() else {
                            continue;
                        };
                        set_static_string_key(entry.mutate_key(), new_name);
                    }
                    TableEntry::Value(_) => {}
                }
            }
        }
    }
}

impl NodeProcessor for FieldRenamer<'_> {
    fn process_local_assign_statement(&mut self, assignment: &mut VariableAssignment) {
        self.rename_constructor(assignment);
    }

    fn process_field_expression(&mut self, field: &mut FieldExpression) {
        let Some(symbol) = prefix_table_symbol(self.model, field.get_prefix()) else {
            return;
        };
        let Some(new_name) = self.renamed_field(symbol, field.get_field().get_name()) else {
            return;
        };
        field.mutate_field().set_name(new_name);
    }

    fn process_index_expression(&mut self, index: &mut IndexExpression) {
        let Some(symbol) = prefix_table_symbol(self.model, index.get_prefix()) else {
            return;
        };
        let Some(field) = static_string(&self.evaluator, index.get_index()) else {
            return;
        };
        let Some(new_name) = self.renamed_field(symbol, &field) else {
            return;
        };
        set_static_string_key(index.mutate_index(), new_name);
    }

    fn process_function_statement(&mut self, function: &mut FunctionStatement) {
        let Some(symbol) = self
            .model
            .resolve_identifier(function.get_name().get_name())
        else {
            return;
        };
        let (field, is_field_name) =
            if let Some(field) = function.get_name().get_field_names().first() {
                (field.get_name().clone(), true)
            } else {
                let Some(method) = function.get_name().get_method() else {
                    return;
                };
                (method.get_name().clone(), false)
            };
        let Some(new_name) = self.renamed_field(symbol, &field) else {
            return;
        };

        let name = function.mutate_function_name();
        if is_field_name {
            name.mutate_field_names()[0].set_name(new_name);
        } else if let Some(method) = name.mutate_method() {
            method.set_name(new_name);
        }
    }
}

/// Verifies that every identifier the renamer can resolve is bound in the
/// model, so a stale or foreign model is rejected before any mutation.
fn validate_identifiers(
    block: &mut Block,
    model: &SemanticModel,
) -> Result<(), RenameTableFieldsError> {
    struct Validator<'a> {
        model: &'a SemanticModel,
        error: Option<RenameTableFieldsError>,
    }

    impl Validator<'_> {
        fn check(&mut self, identifier: &Identifier) {
            if self.error.is_some() {
                return;
            }
            if self.model.resolve_identifier(identifier).is_none() {
                self.error = Some(RenameTableFieldsError::UnresolvedIdentifier {
                    name: identifier.get_name().clone(),
                });
            }
        }

        fn check_parameters<'a>(&mut self, parameters: impl Iterator<Item = &'a TypedIdentifier>) {
            for parameter in parameters {
                self.check(parameter);
            }
        }
    }

    impl NodeProcessor for Validator<'_> {
        fn process_variable_expression(&mut self, identifier: &mut Identifier) {
            self.check(identifier);
        }

        fn process_local_assign_statement(&mut self, assignment: &mut VariableAssignment) {
            for variable in assignment.iter_variables() {
                self.check(variable.get_identifier());
            }
        }

        fn process_local_function_statement(&mut self, function: &mut FunctionAssignment) {
            self.check(function.get_identifier());
            self.check_parameters(function.iter_parameters());
        }

        fn process_function_statement(&mut self, function: &mut FunctionStatement) {
            self.check_parameters(function.iter_parameters());
        }

        fn process_function_expression(&mut self, function: &mut FunctionExpression) {
            self.check_parameters(function.iter_parameters());
        }

        fn process_numeric_for_statement(&mut self, statement: &mut NumericForStatement) {
            self.check(statement.get_identifier().get_identifier());
        }

        fn process_generic_for_statement(&mut self, statement: &mut GenericForStatement) {
            for identifier in statement.iter_identifiers() {
                self.check(identifier.get_identifier());
            }
        }

        fn process_type_function(&mut self, function: &mut TypeFunctionStatement) {
            self.check_parameters(function.iter_parameters());
        }

        fn process_type_field(&mut self, type_field: &mut TypeField) {
            self.check(type_field.get_namespace());
        }
    }

    let mut validator = Validator { model, error: None };
    DefaultVisitor::visit_block(block, &mut validator);

    match validator.error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::{analyze, analyze_with_tokens, generate};

    fn table_symbol(model: &SemanticModel, name: &str) -> SymbolId {
        model
            .symbols
            .iter()
            .find(|symbol| symbol.name == name && symbol.kind == SymbolKind::Local)
            .expect("the local table must exist")
            .id
    }

    #[test]
    fn renames_confined_fields_with_tokens() {
        let (mut block, model) = analyze_with_tokens(
            "local t = { health = 1, ['mana'] = 2 }\nreturn t.health + t['mana']",
        );

        let renamed = rename_table_fields(&mut block, &model).expect("the table is confined");

        assert_eq!(renamed, 2);
        let output = generate(&block);
        assert!(!output.contains("health"), "unexpected: {output}");
        assert!(!output.contains("mana"), "unexpected: {output}");
    }

    #[test]
    fn rejects_a_stale_model_before_mutation() {
        let (_, model) = analyze("local t = { health = 1 }\nreturn t.health");
        let table = table_symbol(&model, "t");
        let mut stale =
            crate::rules::test_support::parse("local t = { health = 1 }\nreturn t.health");
        let original = stale.clone();

        let error = rename_table_field(&mut stale, &model, table, "health", "vitality")
            .expect_err("the model does not belong to the tree");
        assert_eq!(error.code(), "rename-table-field/unresolved-identifier");
        assert_eq!(stale, original);
    }
}
