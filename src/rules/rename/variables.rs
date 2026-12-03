//! Variable, parameter, iteration and explicit-symbol renaming.

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::nodes::{
    is_valid_binding_identifier, Block, Expression, FunctionAssignment, FunctionExpression,
    FunctionStatement, GenericForStatement, Identifier, NumericForStatement, Prefix, Statement,
    Type, TypeField, TypeFunctionStatement, TypedIdentifier, Variable, VariableAssignment,
};
use crate::process::{
    DefaultVisitor, ImmutableProcessor, ImmutableVisitor, NodeProcessor, NodeVisitor, Walk,
};
use crate::semantic::{SemanticModel, SymbolId, SymbolKind};
use crate::utils::Permutator;

use crate::rules::rename::conflicts::{rename_would_conflict, RenamePlanCache};
use crate::rules::rename::globals::ENVIRONMENT_NAME;

type CharPermutator = Permutator<std::str::Chars<'static>>;

const IDENTIFIER_CHARACTERS: &str =
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_0123456789";

fn identifier_permutator() -> CharPermutator {
    Permutator::new(IDENTIFIER_CHARACTERS.chars())
}

/// An error produced while renaming variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameError {
    /// An identifier is not bound in the semantic model, so it cannot be
    /// renamed consistently. This usually means the AST does not match the
    /// analyzed model.
    UnresolvedIdentifier {
        /// The name of the identifier that could not be resolved.
        name: String,
    },
}

impl fmt::Display for RenameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameError::UnresolvedIdentifier { name } => write!(
                f,
                "identifier `{}` is not bound in the semantic model",
                name
            ),
        }
    }
}

impl std::error::Error for RenameError {}

/// Options controlling variable renaming.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenameOptions {
    /// Additional names that generated or targeted identifiers must avoid.
    ///
    /// Built-in Lua and Roblox globals are not reserved implicitly: a global
    /// may be shadowed whenever the scope and control-flow checks prove the
    /// rename cannot capture a live access. `_ENV` and these explicit names
    /// stay reserved in every case.
    pub reserved_names: Vec<String>,
}

/// Renames every renamable non-global symbol to a short generated identifier.
///
/// Symbols are renamed by their [`SymbolId`] bindings, so shadowed locals,
/// parameters, iteration variables and captured upvalues are rewritten
/// consistently regardless of their names. Global symbols keep their names, and
/// so do implicit symbols: a symbol analysis synthesized — the receiver a colon
/// method introduces, or an implicit global — has no declaration to rewrite, so
/// renaming only its occurrences would break the program. Generated identifiers
/// use the shortest names that preserve every binding and avoid `_ENV`,
/// [`RenameOptions::reserved_names`], Lua keywords, and Luau contextual binding
/// keywords. They may intentionally
/// shadow built-in globals when no live global access is captured, and may be
/// reused across disjoint scopes and non-overlapping lifetimes.
///
/// Identifiers are resolved through the structural bindings recorded by
/// semantic analysis, so the pass works on token-less trees. When any
/// identifier cannot be resolved the pass fails without modifying the block.
pub fn rename_variables(
    block: &mut crate::nodes::Block,
    model: &SemanticModel,
) -> Result<usize, RenameError> {
    rename_variables_with_options(block, model, &RenameOptions::default())
}

/// Like [`rename_variables`], with explicit options.
pub fn rename_variables_with_options(
    block: &mut crate::nodes::Block,
    model: &SemanticModel,
    options: &RenameOptions,
) -> Result<usize, RenameError> {
    let candidates: Vec<SymbolId> = model
        .symbols
        .iter()
        .filter(|symbol| {
            symbol.kind != SymbolKind::Global
                && !symbol.is_implicit()
                && symbol.name != ENVIRONMENT_NAME
        })
        .map(|symbol| symbol.id)
        .collect();

    validate_identifiers(block, model)?;

    let reserved: HashSet<&str> = options.reserved_names.iter().map(String::as_str).collect();
    let fixed_targets = fixed_targets_by_name(model);
    let mut assigned: HashMap<String, Vec<SymbolId>> = HashMap::new();
    let mut renames: HashMap<SymbolId, String> = HashMap::new();
    let mut conflicts = RenamePlanCache::new(block, model);

    for &symbol in &candidates {
        let mut permutator = identifier_permutator();
        let name = loop {
            let candidate = permutator
                .next()
                .expect("the identifier permutator always yields names");
            if !is_valid_binding_identifier(&candidate)
                || candidate == ENVIRONMENT_NAME
                || reserved.contains(candidate.as_str())
            {
                continue;
            }

            let mut targets = fixed_targets.get(&candidate).cloned().unwrap_or_default();
            if let Some(assigned) = assigned.get(&candidate) {
                targets.extend(assigned.iter().copied());
            }
            let globals = model
                .symbols
                .iter()
                .filter(|fixed| {
                    fixed.kind == SymbolKind::Global
                        && fixed.id != symbol
                        && fixed.name == candidate
                })
                .map(|fixed| fixed.id)
                .collect::<Vec<_>>();
            if !conflicts.conflict_in_plan(symbol, &targets, &globals) {
                assigned.entry(candidate.clone()).or_default().push(symbol);
                break candidate;
            }
        };
        renames.insert(symbol, name);
    }
    drop(conflicts);

    let mut renamer = Renamer {
        model,
        renames: &renames,
    };
    DefaultVisitor::visit_block(block, &mut renamer);

    Ok(candidates.len())
}

fn fixed_targets_by_name(model: &SemanticModel) -> HashMap<String, Vec<SymbolId>> {
    let mut targets: HashMap<String, Vec<SymbolId>> = HashMap::new();
    for symbol in &model.symbols {
        if symbol.kind != SymbolKind::Global
            && (symbol.is_implicit() || symbol.name == ENVIRONMENT_NAME)
        {
            targets
                .entry(symbol.name.clone())
                .or_default()
                .push(symbol.id);
        }
    }
    targets
}

/// Applies an already conflict-checked symbol-to-name plan.
///
/// This is the shared rewrite hook for heuristic and other targeted naming
/// passes. Identifiers are validated before the first mutation, so a stale or
/// foreign model leaves the block untouched.
pub(super) fn apply_renames(
    block: &mut Block,
    model: &SemanticModel,
    renames: &HashMap<SymbolId, String>,
) -> Result<(), RenameError> {
    validate_identifiers(block, model)?;
    let mut renamer = Renamer { model, renames };
    DefaultVisitor::visit_block(block, &mut renamer);
    Ok(())
}

/// Verifies that every identifier the renamer can rewrite is bound in the
/// model, so a stale or foreign model is rejected before any mutation.
///
/// This is shared with heuristic entry points so no-op, preview and uncovered
/// calls fail fast instead of silently accepting a stale tree.
pub(super) fn validate_identifiers(
    block: &Block,
    model: &SemanticModel,
) -> Result<(), RenameError> {
    struct Validator<'a> {
        model: &'a SemanticModel,
        error: Option<RenameError>,
    }

    impl Validator<'_> {
        fn check(&mut self, identifier: &Identifier) {
            if self.error.is_some() {
                return;
            }
            if self.model.resolve_identifier(identifier).is_none() {
                self.error = Some(RenameError::UnresolvedIdentifier {
                    name: identifier.get_name().clone(),
                });
            }
        }

        fn check_parameters<'a>(&mut self, parameters: impl Iterator<Item = &'a TypedIdentifier>) {
            for parameter in parameters {
                self.check(parameter.get_identifier());
            }
        }
    }

    impl ImmutableProcessor for Validator<'_> {
        fn process_expression(&mut self, expression: &Expression) {
            if let Expression::Identifier(identifier) = expression {
                self.check(identifier);
            }
        }

        fn process_prefix(&mut self, prefix: &Prefix) {
            if let Prefix::Identifier(identifier) = prefix {
                self.check(identifier);
            }
        }

        fn process_variable(&mut self, variable: &Variable) {
            if let Variable::Identifier(identifier) = variable {
                self.check(identifier);
            }
        }

        fn process_typed_identifier(&mut self, identifier: &TypedIdentifier) {
            self.check(identifier.get_identifier());
        }

        fn process_statement(&mut self, statement: &Statement) {
            match statement {
                Statement::LocalAssign(assignment) => {
                    for variable in assignment.iter_variables() {
                        self.check(variable.get_identifier());
                    }
                }
                Statement::LocalFunction(function) => {
                    self.check(function.get_identifier());
                    self.check_parameters(function.iter_parameters());
                }
                Statement::Function(function) => {
                    self.check(function.get_name().get_name());
                    self.check_parameters(function.iter_parameters());
                }
                Statement::NumericFor(statement) => {
                    self.check(statement.get_identifier().get_identifier());
                }
                Statement::GenericFor(statement) => {
                    for identifier in statement.iter_identifiers() {
                        self.check(identifier.get_identifier());
                    }
                }
                Statement::TypeFunction(function) => {
                    self.check_parameters(function.iter_parameters());
                }
                _ => {}
            }
        }

        fn process_type(&mut self, r#type: &Type) {
            if let Type::Field(field) = r#type {
                self.check(field.get_namespace());
            }
        }
    }

    let mut validator = Validator { model, error: None };
    Walk::visit_block(block, &mut validator);

    match validator.error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

struct Renamer<'a> {
    model: &'a SemanticModel,
    renames: &'a HashMap<SymbolId, String>,
}

impl Renamer<'_> {
    fn rename_identifier(&self, identifier: &mut Identifier) {
        let symbol = self
            .model
            .resolve_identifier(identifier)
            .expect("identifiers were validated before the rewrite");
        if let Some(name) = self.renames.get(&symbol) {
            identifier.set_name(name.clone());
        }
    }

    fn rename_typed_identifier(&self, identifier: &mut TypedIdentifier) {
        self.rename_identifier(identifier);
    }

    fn rename_parameters<'a>(&self, parameters: impl Iterator<Item = &'a mut TypedIdentifier>) {
        for parameter in parameters {
            self.rename_typed_identifier(parameter);
        }
    }
}

impl NodeProcessor for Renamer<'_> {
    fn process_variable_expression(&mut self, identifier: &mut Identifier) {
        self.rename_identifier(identifier);
    }

    fn process_local_assign_statement(&mut self, assignment: &mut VariableAssignment) {
        for variable in assignment.iter_mut_variables() {
            self.rename_typed_identifier(variable);
        }
    }

    fn process_local_function_statement(&mut self, function: &mut FunctionAssignment) {
        self.rename_identifier(function.mutate_identifier());
        self.rename_parameters(function.iter_mut_parameters());
    }

    fn process_function_statement(&mut self, function: &mut FunctionStatement) {
        self.rename_parameters(function.iter_mut_parameters());
    }

    fn process_function_expression(&mut self, function: &mut FunctionExpression) {
        self.rename_parameters(function.iter_mut_parameters());
    }

    fn process_numeric_for_statement(&mut self, statement: &mut NumericForStatement) {
        self.rename_typed_identifier(statement.mutate_identifier());
    }

    fn process_generic_for_statement(&mut self, statement: &mut GenericForStatement) {
        for identifier in statement.iter_mut_identifiers() {
            self.rename_typed_identifier(identifier);
        }
    }

    fn process_type_function(&mut self, function: &mut TypeFunctionStatement) {
        self.rename_parameters(function.iter_mut_parameters());
    }

    fn process_type_field(&mut self, type_field: &mut TypeField) {
        self.rename_identifier(type_field.mutate_namespace());
    }
}

/// An error produced while renaming one symbol to a chosen name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameSymbolError {
    /// The requested name is not a valid Lua binding identifier.
    UnsupportedIdentifier {
        /// The requested name.
        name: String,
    },
    /// The symbol is not part of the semantic model.
    UnknownSymbol,
    /// The symbol was synthesized by analysis and has no declaration to rename.
    ImplicitSymbol,
    /// An identifier with the requested name is visible where the renamed
    /// symbol is, or the requested name is `_ENV`/an explicitly reserved name,
    /// so the rename would capture, be captured, or change global lookup.
    Conflict {
        /// The conflicting identifier. For a protected source `_ENV` this is
        /// `_ENV`; otherwise it is the requested target name.
        name: String,
    },
    /// The tree does not match the model: an identifier is unbound.
    UnresolvedIdentifier {
        /// The unbound identifier.
        name: String,
    },
}

impl RenameSymbolError {
    /// Returns a stable machine readable code for this error.
    pub fn code(&self) -> &'static str {
        match self {
            RenameSymbolError::UnsupportedIdentifier { .. } => "rename/unsupported-identifier",
            RenameSymbolError::UnknownSymbol => "rename/unknown-symbol",
            RenameSymbolError::ImplicitSymbol => "rename/implicit-symbol",
            RenameSymbolError::Conflict { .. } => "rename/conflict",
            RenameSymbolError::UnresolvedIdentifier { .. } => "rename/unresolved-identifier",
        }
    }
}

impl fmt::Display for RenameSymbolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameSymbolError::UnsupportedIdentifier { name } => {
                write!(f, "`{name}` is not a valid identifier")
            }
            RenameSymbolError::UnknownSymbol => write!(f, "the symbol is not in the model"),
            RenameSymbolError::ImplicitSymbol => {
                write!(f, "the symbol has no declaration to rename")
            }
            RenameSymbolError::Conflict { name } => write!(
                f,
                "renaming to `{name}` would conflict with a visible identifier"
            ),
            RenameSymbolError::UnresolvedIdentifier { name } => {
                write!(f, "identifier `{name}` is not bound in the semantic model")
            }
        }
    }
}

impl std::error::Error for RenameSymbolError {}

/// Renames a single symbol to `new_name`, rewriting its declaration and every
/// reference bound to it.
///
/// The rename is rejected before any mutation when `new_name` is not a valid
/// binding identifier, is `_ENV`, or is supplied in
/// [`RenameOptions::reserved_names`];
/// when the symbol is not part of the model; when the tree does not match the
/// model; or when the rename would change which binding an occurrence resolves
/// to. Built-in Lua and Roblox globals are shadowable when the scope and
/// control-flow proofs show that no live global access is captured.
///
/// This is the convenience form of [`rename_symbol_with_options`] with no
/// additional reserved names.
pub fn rename_symbol(
    block: &mut Block,
    model: &SemanticModel,
    symbol: SymbolId,
    new_name: &str,
) -> Result<(), RenameSymbolError> {
    rename_symbol_with_options(block, model, symbol, new_name, &RenameOptions::default())
}

/// Like [`rename_symbol`], with explicit renaming options.
///
/// `reserved_names` are rejected in addition to `_ENV`. Built-in Lua and Roblox
/// globals are handled by the same scope and control-flow conflict proof as any
/// other target and may be shadowed when that proof succeeds. This additive form
/// keeps [`rename_symbol`]'s signature stable for callers that need additional
/// host-specific reservations.
pub fn rename_symbol_with_options(
    block: &mut Block,
    model: &SemanticModel,
    symbol: SymbolId,
    new_name: &str,
    options: &RenameOptions,
) -> Result<(), RenameSymbolError> {
    if !is_valid_binding_identifier(new_name) {
        return Err(RenameSymbolError::UnsupportedIdentifier {
            name: new_name.to_owned(),
        });
    }
    if model.symbols.get(symbol.index()).map(|symbol| symbol.id) != Some(symbol) {
        return Err(RenameSymbolError::UnknownSymbol);
    }
    if model.symbol(symbol).is_implicit() {
        return Err(RenameSymbolError::ImplicitSymbol);
    }

    validate_identifiers(block, model).map_err(|error| match error {
        RenameError::UnresolvedIdentifier { name } => {
            RenameSymbolError::UnresolvedIdentifier { name }
        }
    })?;

    // `_ENV` is not an ordinary local: every global access in its scope is
    // implicitly rooted at it. Give it the stable conflict error rather than
    // adding a new enum variant.
    if model.symbol(symbol).name == ENVIRONMENT_NAME {
        return Err(RenameSymbolError::Conflict {
            name: ENVIRONMENT_NAME.to_owned(),
        });
    }

    if is_reserved_rename_target(new_name, options) {
        return Err(RenameSymbolError::Conflict {
            name: new_name.to_owned(),
        });
    }

    if rename_would_conflict(block, model, symbol, new_name) {
        return Err(RenameSymbolError::Conflict {
            name: new_name.to_owned(),
        });
    }

    let mut renames = HashMap::new();
    renames.insert(symbol, new_name.to_owned());
    let mut renamer = Renamer {
        model,
        renames: &renames,
    };
    DefaultVisitor::visit_block(block, &mut renamer);
    Ok(())
}

fn is_reserved_rename_target(name: &str, options: &RenameOptions) -> bool {
    name == ENVIRONMENT_NAME
        || options
            .reserved_names
            .iter()
            .any(|reserved| reserved == name)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::{analyze_with_tokens, generate, parse};
    use crate::semantic::{SemanticAnalyzer, SymbolKind};

    #[test]
    fn renames_locals_consistently() {
        let (mut block, model) = analyze_with_tokens("local long_name = 1\nreturn long_name");

        let renamed =
            rename_variables(&mut block, &model).expect("renaming must succeed with tokens");

        assert_eq!(renamed, 1);
        let output = generate(&block);
        assert!(!output.contains("long_name"), "unexpected: {output}");

        let reparsed = parse(&output);
        let new_model = SemanticAnalyzer::new()
            .analyze(&reparsed)
            .expect("renamed code must analyze");
        let local = new_model
            .symbols
            .iter()
            .find(|symbol| symbol.kind == SymbolKind::Local)
            .expect("the renamed local must exist");
        assert_eq!(local.read_count, 1);
        assert_eq!(local.write_count, 1);
    }

    #[test]
    fn preserves_shadowing_bindings() {
        let (mut block, model) = analyze_with_tokens(
            r#"
            local value = 1
            do
                local value = 2
                print(value)
            end
            print(value)
            "#,
        );

        let renamed =
            rename_variables(&mut block, &model).expect("renaming must succeed with tokens");
        assert_eq!(renamed, 2);

        let output = generate(&block);
        let reparsed = parse(&output);
        let new_model = SemanticAnalyzer::new()
            .analyze(&reparsed)
            .expect("renamed code must analyze");

        let mut locals: Vec<_> = new_model
            .symbols
            .iter()
            .filter(|symbol| symbol.kind == SymbolKind::Local)
            .collect();
        locals.sort_by_key(|symbol| symbol.id);
        assert_eq!(locals.len(), 2);
        assert_eq!(
            locals[0].name, locals[1].name,
            "non-overlapping shadowed locals should reuse the shortest name"
        );
        assert_eq!(locals[0].read_count, 1);
        assert_eq!(locals[1].read_count, 1);
    }

    #[test]
    fn keeps_global_references() {
        let (mut block, model) = analyze_with_tokens("local print = print\nprint(\"x\")");

        rename_variables(&mut block, &model).expect("renaming must succeed with tokens");

        let output = generate(&block);
        assert_eq!(
            output.matches("print").count(),
            1,
            "only the global reference keeps its name: {output}"
        );
    }

    #[test]
    fn renames_captured_upvalues_consistently() {
        let (mut block, model) = analyze_with_tokens(
            r#"
            local captured = 1
            local function f()
                return captured
            end
            return f
            "#,
        );

        rename_variables(&mut block, &model).expect("renaming must succeed with tokens");

        let output = generate(&block);
        assert!(!output.contains("captured"), "unexpected: {output}");
        assert!(!output.contains("function f"), "unexpected: {output}");

        let reparsed = parse(&output);
        let new_model = SemanticAnalyzer::new()
            .analyze(&reparsed)
            .expect("renamed code must analyze");
        let captured = new_model
            .symbols
            .iter()
            .find(|symbol| symbol.capturing_scopes.len() == 1)
            .expect("the captured symbol must still be captured");
        assert_eq!(captured.read_count, 1);
    }

    #[test]
    fn renames_parameters_and_iteration_variables() {
        let (mut block, model) = analyze_with_tokens(
            r#"
            local function f(long_parameter)
                for index = 1, 10 do
                    return long_parameter + index
                end
            end
            return f
            "#,
        );

        let renamed =
            rename_variables(&mut block, &model).expect("renaming must succeed with tokens");
        assert_eq!(renamed, 3, "function, parameter and iteration variable");

        let output = generate(&block);
        assert!(!output.contains("long_parameter"), "unexpected: {output}");
        assert!(!output.contains("index"), "unexpected: {output}");
        parse(&output);
    }

    #[test]
    fn works_without_token_data() {
        let mut block = parse("local long_name = 1\nreturn long_name");
        let model = SemanticAnalyzer::new()
            .analyze(&block)
            .expect("semantic analysis must succeed");

        let renamed =
            rename_variables(&mut block, &model).expect("token-less symbols must be renamed");

        assert!(renamed >= 1);
        assert!(
            !generate(&block).contains("long_name"),
            "the local must be renamed: {}",
            generate(&block)
        );
    }

    #[test]
    fn rename_symbol_rewrites_one_variable_only() {
        let (mut block, model) = analyze_with_tokens("local a = 2\nlocal function a() end");
        let first_a = model
            .scope(model.chunk_scope())
            .symbols
            .iter()
            .copied()
            .find(|symbol| model.symbol(*symbol).name == "a")
            .expect("the first a");

        rename_symbol(&mut block, &model, first_a, "b").expect("the rename is conflict-free");

        let output = generate(&block);
        assert!(output.contains("local b = 2"), "unexpected: {output}");
        assert!(
            output.contains("local function a()"),
            "the shadowing declaration must be untouched: {output}"
        );
    }

    #[test]
    fn rename_symbol_rejects_an_unsupported_name() {
        let (mut block, model) = analyze_with_tokens("local a = 1");
        let a = model.scope(model.chunk_scope()).symbols[0];

        let error = rename_symbol(&mut block, &model, a, "\u{FEFF}").expect_err("invalid name");
        assert_eq!(error.code(), "rename/unsupported-identifier");
        assert_eq!(generate(&block).trim(), "local a = 1");
    }

    #[test]
    fn rename_symbol_rejects_a_visible_conflict() {
        let (mut block, model) = analyze_with_tokens("local a, b = 1, 2");
        let a = model
            .scope(model.chunk_scope())
            .symbols
            .iter()
            .copied()
            .find(|symbol| model.symbol(*symbol).name == "a")
            .expect("a");

        let error = rename_symbol(&mut block, &model, a, "b").expect_err("b is visible");
        assert_eq!(error.code(), "rename/conflict");
        assert_eq!(
            error.to_string(),
            "renaming to `b` would conflict with a visible identifier"
        );
        assert_eq!(generate(&block).trim(), "local a, b = 1, 2");
    }

    #[test]
    fn rename_symbol_rejects_an_unknown_symbol() {
        let (mut block, model) = analyze_with_tokens("local a = 1");
        let error = rename_symbol(&mut block, &model, SymbolId(9_999), "b")
            .expect_err("the symbol is not in the model");
        assert_eq!(error.code(), "rename/unknown-symbol");
    }
}
