use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::cfg::analysis::{Liveness, Reachability};
use crate::cfg::{build_chunk, build_function, BlockId, ControlFlowGraph};
use crate::nodes::{
    Block, FunctionAssignment, FunctionExpression, FunctionStatement, GenericForStatement,
    Identifier, NumericForStatement, Statement, TypeField, TypeFunctionStatement, TypedIdentifier,
    VariableAssignment,
};
use crate::process::utils::{identifier_permutator, is_valid_identifier};
use crate::process::{
    DefaultVisitor, ImmutableProcessor, ImmutableVisitor, NodeProcessor, NodeVisitor, Walk,
};
use crate::semantic::{ScopeId, SemanticModel, SymbolId, SymbolKind};

use super::globals::{DEFAULT as DEFAULT_GLOBALS, ENVIRONMENT_NAME, ROBLOX as ROBLOX_GLOBALS};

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
    /// Additional names that generated identifiers must avoid.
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
/// are globally unique and avoid every global, every original symbol name, the
/// default host globals, `_ENV`, and Lua keywords.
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

    let mut reserved: HashSet<String> = HashSet::new();
    reserved.extend(DEFAULT_GLOBALS.iter().map(|name| (*name).to_owned()));
    reserved.extend(ROBLOX_GLOBALS.iter().map(|name| (*name).to_owned()));
    reserved.insert(ENVIRONMENT_NAME.to_owned());
    reserved.extend(model.symbols.iter().map(|symbol| symbol.name.clone()));
    reserved.extend(options.reserved_names.iter().cloned());

    let mut permutator = identifier_permutator();
    let mut renames: HashMap<SymbolId, String> = HashMap::new();

    for &symbol in &candidates {
        let name = loop {
            let candidate = permutator
                .next()
                .expect("the identifier permutator always yields names");
            if is_valid_identifier(&candidate) && !reserved.contains(&candidate) {
                reserved.insert(candidate.clone());
                break candidate;
            }
        };
        renames.insert(symbol, name);
    }

    let mut renamer = Renamer {
        model,
        renames: &renames,
    };
    DefaultVisitor::visit_block(block, &mut renamer);

    Ok(candidates.len())
}

/// Verifies that every identifier the renamer can rewrite is bound in the
/// model, so a stale or foreign model is rejected before any mutation.
fn validate_identifiers(
    block: &mut crate::nodes::Block,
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
    /// The requested name is not a valid Lua identifier.
    UnsupportedIdentifier {
        /// The requested name.
        name: String,
    },
    /// The symbol is not part of the semantic model.
    UnknownSymbol,
    /// The symbol was synthesized by analysis and has no declaration to rename.
    ImplicitSymbol,
    /// An identifier with the requested name is visible where the renamed
    /// symbol is, or the requested name is a protected environment/host
    /// binding, so the rename would capture, be captured, or change global
    /// lookup.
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
/// identifier, is a reserved host global, `_ENV`, or a name supplied in
/// [`RenameOptions::reserved_names`]; when the symbol is not part of the model;
/// when the tree does not match the model; or when the rename would change
/// which binding an occurrence resolves to.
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
/// `reserved_names` are rejected in addition to the built-in host globals and
/// `_ENV`. This additive form keeps [`rename_symbol`]'s signature stable for
/// callers that do not need host-specific reservations.
pub fn rename_symbol_with_options(
    block: &mut Block,
    model: &SemanticModel,
    symbol: SymbolId,
    new_name: &str,
    options: &RenameOptions,
) -> Result<(), RenameSymbolError> {
    if !is_valid_identifier(new_name) {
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
        || DEFAULT_GLOBALS.contains(&name)
        || ROBLOX_GLOBALS.contains(&name)
        || options
            .reserved_names
            .iter()
            .any(|reserved| reserved == name)
}

/// Returns whether renaming `symbol` to `new_name` would change the binding of
/// an occurrence.
///
/// The check is intentionally layered:
///
/// * captured symbols and synthesized receivers fall back to the full lexical
///   visibility check, because a nested function's execution cannot be bounded
///   by the enclosing function's intra-procedural liveness;
/// * declarations in the same scope are compared with CFG liveness and
///   reachability, so an unused or already-dead binding does not block a
///   genuinely disjoint rename;
/// * a declaration in an ancestor or descendant scope only conflicts when the
///   other symbol is actually referenced inside the scope where the new name
///   would shadow it.
fn rename_would_conflict(
    block: &Block,
    model: &SemanticModel,
    symbol: SymbolId,
    new_name: &str,
) -> bool {
    if model
        .symbols
        .iter()
        .any(|candidate| candidate.kind == SymbolKind::Global && candidate.name == new_name)
    {
        return true;
    }

    let declaring = model.symbol(symbol).declaring_scope;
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

    if targets.is_empty() {
        return false;
    }

    // A capture can be observed after the renamed function returns. The
    // intra-procedural graph does not model that lifetime, so retain the
    // original conservative lexical proof in that case.
    if model.symbol(symbol).is_captured()
        || targets.iter().any(|target| {
            model.symbol(*target).is_captured() || model.symbol(*target).is_implicit()
        })
    {
        return lexical_conflict(model, symbol, new_name);
    }

    let Some(function_scope) = model.function_scope_of(declaring) else {
        return lexical_conflict(model, symbol, new_name);
    };

    // Build the enclosing function/chunk graph even when the current target
    // is in an ancestor or descendant scope: a CFG/model mismatch means the
    // liveness proof is unavailable, and the caller must fall back to the
    // conservative lexical check for the whole rename.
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
    let cfg_and_liveness = (cfg, liveness);

    for target in targets {
        let target_scope = model.symbol(target).declaring_scope;
        if target_scope == declaring {
            let (cfg, liveness) = &cfg_and_liveness;
            let Some(conflict) =
                same_scope_conflict(cfg, liveness, model, declaring, symbol, target)
            else {
                return lexical_conflict(model, symbol, new_name);
            };
            if conflict {
                return true;
            }
        } else if scope_is_within(declaring, target_scope, model) {
            // The target is declared in an ancestor scope and is shadowed by
            // the rename wherever it is visible here. It only matters if it is
            // actually referenced in that shadowed region.
            if symbol_used_in_scope(model, target, declaring) {
                return true;
            }
        } else if scope_is_within(target_scope, declaring, model) {
            // The target is an inner declaration. It shadows the renamed outer
            // binding only inside its own scope, so an outer reference there
            // would be captured by the rename.
            if symbol_used_in_scope(model, symbol, target_scope) {
                return true;
            }
        }
    }

    false
}

#[derive(Copy, Clone)]
struct DeclarationPosition {
    block: BlockId,
    index: usize,
}

fn same_scope_conflict(
    cfg: &ControlFlowGraph,
    liveness: &Liveness,
    model: &SemanticModel,
    scope: ScopeId,
    symbol: SymbolId,
    target: SymbolId,
) -> Option<bool> {
    let symbols = &model.scope(scope).symbols;
    let symbol_order = symbols.iter().position(|candidate| *candidate == symbol)?;
    let target_order = symbols.iter().position(|candidate| *candidate == target)?;
    let reachability = Reachability::analyze(cfg);
    // Parameters and iteration variables have no declaration statement. If
    // either side is one of those, the intra-procedural proof cannot place the
    // definition, so the caller must use the lexical fallback.
    let symbol_any = declaration_position(cfg, model, symbol, &reachability, false)?;
    let target_any = declaration_position(cfg, model, target, &reachability, false)?;

    // A single `local a, b = ...` introduces both names at the same point.
    // Renaming one to the other would produce `local b, b = ...`, so there is
    // no lifetime proof that can make the rename safe. This mirrors the
    // conservative treatment of loop variables and parameters.
    if symbol_any.block == target_any.block && symbol_any.index == target_any.index {
        return Some(true);
    }

    let symbol_declaration = declaration_position(cfg, model, symbol, &reachability, true);
    let target_declaration = declaration_position(cfg, model, target, &reachability, true);

    // If either declaration is unreachable, the name is not active on any
    // executable path where the two bindings could overlap.
    let (Some(symbol_declaration), Some(target_declaration)) =
        (symbol_declaration, target_declaration)
    else {
        return Some(false);
    };

    if symbol_order < target_order {
        // The target declaration comes later and shadows the renamed symbol
        // from that point on. The renamed symbol must not still be live after
        // the shadowing declaration. The write-count check is deliberately
        // conservative for reassignments: liveness tracks reads, not whether
        // each write executes before or after the shadowing point, so this
        // rejects a pre-shadow reassignment too. Refining it needs a separate
        // CFG order proof for every write.
        Some(
            liveness.is_live_after_statement(
                target_declaration.block,
                target_declaration.index,
                symbol,
            ) || model.symbol(symbol).write_count > 1,
        )
    } else {
        // The target already exists when the renamed symbol is declared. Its
        // value must be dead after that point. As above, any second write keeps
        // the conservative conflict because it may execute after the shadow.
        Some(
            liveness.is_live_after_statement(
                symbol_declaration.block,
                symbol_declaration.index,
                target,
            ) || model.symbol(target).write_count > 1,
        )
    }
}

fn declaration_position(
    cfg: &ControlFlowGraph,
    model: &SemanticModel,
    symbol: SymbolId,
    reachability: &Reachability,
    reachable_only: bool,
) -> Option<DeclarationPosition> {
    for block in cfg.iter_block_ids() {
        if reachable_only && !reachability.is_reachable(block) {
            continue;
        }
        let basic = cfg.block(block);
        for (index, statement) in basic.statements.iter().enumerate() {
            let declares = match statement {
                Statement::LocalAssign(assignment) => assignment.iter_variables().any(|variable| {
                    model.resolve_identifier(variable.get_identifier()) == Some(symbol)
                }),
                Statement::LocalFunction(function) => {
                    model.resolve_identifier(function.get_identifier()) == Some(symbol)
                }
                _ => false,
            };
            if declares {
                return Some(DeclarationPosition { block, index });
            }
        }
    }
    None
}

fn symbol_used_in_scope(model: &SemanticModel, symbol: SymbolId, scope: ScopeId) -> bool {
    model
        .try_uses_of(symbol)
        .unwrap_or(&[])
        .iter()
        .any(|usage| scope_is_within(usage.scope, scope, model))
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

/// The original conservative conflict check: reject whenever another local
/// with the target name is visible from the renamed symbol's declaring scope,
/// in any ancestor or descendant scope.
///
/// This remains the fallback when liveness cannot prove a lifetime bound.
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
        candidate.kind == SymbolKind::Global && candidate.name == new_name && candidate.id != symbol
    })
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
        assert_ne!(
            locals[0].name, locals[1].name,
            "shadowed locals must receive distinct names"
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
