//! Read-only heuristic identifier suggestion from closed specifications and
//! pure top-level function exports.
//!
//! This pass is deterministic, never mutates the AST, and never checks naming
//! conflicts or rewrites bindings. Callers receive candidate names and apply
//! them through [`variables::rename_symbol`](super::variables::rename_symbol) or
//! [`variables::rename_symbol_with_options`](super::variables::rename_symbol_with_options).
//!
//! Modules are organized strictly across three responsibilities:
//! * `exact` matches closed language and Roblox engine specifications.
//! * `exports` infers names for unambiguous pure top-level function exports.
//! * `sanitize` validates export keys with a pure-string vocabulary and
//!   n-gram decoder with zero AST/semantic imports.

mod chains;
mod exact;
mod exports;
mod names;
mod sanitize;
mod support;
mod tracker;

use std::collections::HashSet;
use std::fmt;

use crate::nodes::{
    is_valid_binding_identifier, AssignStatement, Block, Expression, FunctionCall, Prefix,
    Statement, Variable, VariableAssignment,
};
use crate::process::{ImmutableProcessor, ImmutableVisitor, Walk};
use crate::rules::rename::globals::ENVIRONMENT_NAME;
use crate::rules::rename::variables::{validate_identifiers, RenameError};
use crate::semantic::{SemanticModel, SymbolId, SymbolKind};

use self::exact::callbacks::{self, CallbackMatch};
use self::exports::ExportIndex;
use self::tracker::{KnownInstance, Tracker};

pub use names::NamingStyle;

/// A caller-defined pattern that takes precedence over the built-in rules.
///
/// A rule matches a call method (`receiver:member(...)`) or a field read
/// (`receiver.member`). When `receiver` is set, it must name an immutable
/// global root (for example `"game"` or `"math"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomHeuristicRule {
    /// Optional immutable global root name the receiver must resolve to.
    pub receiver: Option<String>,
    /// The field or method name to match.
    pub member: String,
    /// The source text used to build the candidate identifier.
    pub name: String,
}

impl CustomHeuristicRule {
    /// Creates a rule that matches `member` on any receiver.
    pub fn new(member: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            receiver: None,
            member: member.into(),
            name: name.into(),
        }
    }

    /// Restricts this rule to an immutable global receiver such as `"game"`.
    pub fn with_receiver(mut self, receiver: impl Into<String>) -> Self {
        self.receiver = Some(receiver.into());
        self
    }
}

/// Options controlling heuristic name suggestion.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeuristicOptions {
    /// Style for services, properties, getters and callback parameters.
    pub naming_style: NamingStyle,
    /// Reserved naming style retained for API compatibility.
    pub module_style: NamingStyle,
    /// Caller-defined patterns checked before the built-in catalog.
    pub custom_rules: Vec<CustomHeuristicRule>,
}

/// One read-only heuristic name suggestion for a symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameSuggestion {
    /// The binding covered by the heuristic rule.
    pub symbol: SymbolId,
    /// The binding's current name in the analyzed model.
    pub current_name: String,
    /// The suggested replacement identifier.
    pub suggested_name: String,
}

/// An error produced while validating inputs for heuristic suggestion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeuristicError {
    /// The tree does not match the model: an identifier is unbound.
    UnresolvedIdentifier {
        /// The unbound identifier.
        name: String,
    },
    /// The requested single-symbol target is not part of the model.
    UnknownSymbol,
}

impl HeuristicError {
    /// Returns a stable machine-readable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnresolvedIdentifier { .. } => "heuristic-naming/unresolved-identifier",
            Self::UnknownSymbol => "heuristic-naming/unknown-symbol",
        }
    }
}

impl fmt::Display for HeuristicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnresolvedIdentifier { name } => {
                write!(f, "identifier `{name}` is not bound in the semantic model")
            }
            Self::UnknownSymbol => write!(f, "the symbol is not in the model"),
        }
    }
}

impl std::error::Error for HeuristicError {}

impl From<RenameError> for HeuristicError {
    fn from(error: RenameError) -> Self {
        match error {
            RenameError::UnresolvedIdentifier { name } => Self::UnresolvedIdentifier { name },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameKind {
    Default,
    Service,
    StdlibGlobal,
    Preformatted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CandidateMatch {
    pub(crate) text: String,
    pub(crate) kind: NameKind,
}

pub(crate) fn plain(text: String, kind: NameKind) -> CandidateMatch {
    CandidateMatch { text, kind }
}

pub(crate) struct MatchContext<'a, 'm> {
    pub(crate) model: &'m SemanticModel,
    pub(crate) tracker: &'a Tracker<'m>,
    pub(crate) options: &'a HeuristicOptions,
}

impl MatchContext<'_, '_> {
    pub(crate) fn match_candidate(&self, expression: &Expression) -> Option<CandidateMatch> {
        let expression = support::unwrap_expression(expression);
        self.match_core_candidate(expression)
            .or_else(|| chains::match_expression(self, expression))
    }

    pub(crate) fn match_core_candidate(&self, expression: &Expression) -> Option<CandidateMatch> {
        let expression = support::unwrap_expression(expression);
        self.match_custom(expression)
            .or_else(|| exact::match_plain(self, expression))
    }

    /// Formats a closed-table match for chain-agreement checks.
    pub(crate) fn format_match(&self, candidate: &CandidateMatch) -> Option<String> {
        format_candidate_name(&candidate.text, candidate.kind, self.options)
    }

    fn match_custom(&self, expression: &Expression) -> Option<CandidateMatch> {
        for rule in &self.options.custom_rules {
            if rule.matches(self, expression) {
                return Some(plain(rule.name.clone(), NameKind::Default));
            }
        }
        None
    }

    fn root_name(&self, prefix: &Prefix) -> Option<String> {
        let identifier = support::direct_identifier(prefix)?;
        let symbol = self.model.resolve_identifier(identifier)?;
        let root = self.model.try_immutable_alias_root(symbol)?;
        let root = self.model.symbol(root);
        if root.kind == SymbolKind::Global && root.write_count == 0 {
            Some(root.name.clone())
        } else {
            None
        }
    }
}

impl CustomHeuristicRule {
    fn matches(&self, context: &MatchContext<'_, '_>, expression: &Expression) -> bool {
        let unwrapped = support::unwrap_expression(expression);
        let (member, prefix) = if let Expression::Call(call) = unwrapped {
            let Some((method, prefix)) = support::method_call_parts(call) else {
                return false;
            };
            (method.get_name().clone(), prefix)
        } else if let Some((prefix, member)) = support::member_access(unwrapped) {
            (member, prefix)
        } else {
            return false;
        };
        if member != self.member {
            return false;
        }
        match &self.receiver {
            Some(receiver) => context.root_name(prefix).as_ref() == Some(receiver),
            None => true,
        }
    }
}

#[derive(Debug)]
struct Candidate {
    symbol: SymbolId,
    current_name: String,
    text: String,
    kind: NameKind,
}

struct Collector<'a> {
    model: &'a SemanticModel,
    options: &'a HeuristicOptions,
    exports: &'a ExportIndex,
    tracker: Tracker<'a>,
    seen: HashSet<SymbolId>,
    candidates: Vec<Candidate>,
}

impl<'a> Collector<'a> {
    fn new(
        model: &'a SemanticModel,
        options: &'a HeuristicOptions,
        exports: &'a ExportIndex,
    ) -> Self {
        Self {
            model,
            options,
            exports,
            tracker: Tracker::new(model),
            seen: HashSet::new(),
            candidates: Vec::new(),
        }
    }

    fn context(&self) -> MatchContext<'_, 'a> {
        MatchContext {
            model: self.model,
            tracker: &self.tracker,
            options: self.options,
        }
    }

    fn eligible(&self, symbol: SymbolId) -> bool {
        let info = self.model.symbol(symbol);
        info.kind != SymbolKind::Global
            && !info.is_implicit()
            && info.name != "_"
            && info.name != ENVIRONMENT_NAME
    }

    fn push_candidate(&mut self, symbol: SymbolId, text: String, kind: NameKind) {
        if !self.seen.insert(symbol) {
            return;
        }
        let current_name = self.model.symbol(symbol).name.clone();
        self.candidates.push(Candidate {
            symbol,
            current_name,
            text,
            kind,
        });
    }

    fn collect_local(&mut self, assignment: &VariableAssignment) {
        for (variable, value) in assignment.iter_variables().zip(assignment.iter_values()) {
            let Some(symbol) = self.model.resolve_identifier(variable.get_identifier()) else {
                continue;
            };
            if !self.eligible(symbol) {
                continue;
            }

            let annotation = variable
                .get_type()
                .and_then(|r#type| self.tracker.infer_type(r#type));
            let inferred = annotation.or_else(|| self.tracker.infer_expression(value));
            if self.model.try_is_immutable(symbol) == Some(true) {
                let matched = {
                    let context = self.context();
                    context.match_candidate(value)
                };
                if let Some(candidate) = matched {
                    self.push_candidate(symbol, candidate.text, candidate.kind);
                } else if let Some(export_name) =
                    self.exports
                        .inferred_export_name(symbol, self.model, self.options)
                {
                    self.push_candidate(symbol, export_name, NameKind::Preformatted);
                }
            }
            if let Some(instance) = inferred {
                self.tracker.track(symbol, instance);
            }
        }
    }

    fn collect_local_function(&mut self, function: &crate::nodes::FunctionAssignment) {
        let Some(symbol) = self.model.resolve_identifier(function.get_identifier()) else {
            return;
        };
        if !self.eligible(symbol) || self.model.try_is_immutable(symbol) != Some(true) {
            return;
        }
        if let Some(export_name) =
            self.exports
                .inferred_export_name(symbol, self.model, self.options)
        {
            self.push_candidate(symbol, export_name, NameKind::Preformatted);
        }
    }

    fn track_global_assign(&mut self, assignment: &AssignStatement) {
        for (variable, value) in assignment.iter_variables().zip(assignment.iter_values()) {
            let Variable::Identifier(identifier) = variable else {
                continue;
            };
            let Some(symbol) = self.model.resolve_identifier(identifier) else {
                continue;
            };
            if let Some(instance) = self.tracker.infer_expression(value) {
                self.tracker.track_single_write_global(symbol, instance);
            }
        }
    }

    fn collect_generic_for(&mut self, statement: &crate::nodes::GenericForStatement) {
        let Some(role) = self.iterator_role(statement) else {
            return;
        };
        let identifiers: Vec<_> = statement.iter_identifiers().collect();
        let [first, second] = identifiers.as_slice() else {
            return;
        };
        if first.get_name() != "_" || second.get_name() == "_" {
            return;
        }
        let Some(symbol) = self.model.resolve_identifier(second) else {
            return;
        };
        if !self.eligible(symbol) {
            return;
        }

        self.push_candidate(symbol, role.to_owned(), NameKind::Default);
        if role == "player" {
            self.tracker
                .track(symbol, KnownInstance::Instance("Player".to_owned()));
        }
    }

    fn iterator_role(&self, statement: &crate::nodes::GenericForStatement) -> Option<&'static str> {
        let expression = statement.iter_expressions().next()?;
        let call = self.iterator_call(expression)?;
        let (method, prefix) = support::method_call_parts(call)?;
        let receiver = self.tracker.infer_prefix(prefix)?;
        match method.get_name().as_str() {
            "GetPlayers" | "GetChildren" if receiver.is_service("Players") => Some("player"),
            "GetTags" if receiver.is_service("CollectionService") => Some("tag"),
            _ => None,
        }
    }

    fn iterator_call<'b>(&self, expression: &'b Expression) -> Option<&'b FunctionCall> {
        let Expression::Call(call) = support::unwrap_expression(expression) else {
            return None;
        };
        if call.get_method().is_some() {
            return Some(call);
        }
        let Prefix::Identifier(identifier) = call.get_prefix() else {
            return Some(call);
        };
        if matches!(identifier.get_name().as_str(), "pairs" | "ipairs")
            && self
                .model
                .identifier_resolves_to_global(identifier, identifier.get_name())
        {
            let inner = support::first_argument(call)?;
            return self.iterator_call(inner);
        }
        Some(call)
    }

    fn collect_callbacks(&mut self, matches: Vec<CallbackMatch>) {
        for callback in matches {
            self.push_candidate(callback.symbol, callback.text, NameKind::Default);
            if let Some(instance) = callback.instance {
                self.tracker.track(callback.symbol, instance);
            }
        }
    }
}

impl ImmutableProcessor for Collector<'_> {
    fn process_statement(&mut self, statement: &Statement) {
        match statement {
            Statement::LocalAssign(assignment) => self.collect_local(assignment),
            Statement::LocalFunction(function) => self.collect_local_function(function),
            Statement::GenericFor(statement) => self.collect_generic_for(statement),
            Statement::Assign(assignment) => {
                let matches = {
                    let context = self.context();
                    callbacks::match_assign(&context, assignment)
                };
                self.collect_callbacks(matches);
            }
            Statement::Function(function) => {
                let matches = {
                    let context = self.context();
                    callbacks::match_function(&context, function)
                };
                self.collect_callbacks(matches);
            }
            _ => {}
        }
    }

    fn process_function_call(&mut self, call: &FunctionCall) {
        let matches = {
            let context = self.context();
            callbacks::match_call(&context, call)
        };
        self.collect_callbacks(matches);
    }
}

fn collect(block: &Block, model: &SemanticModel, options: &HeuristicOptions) -> Vec<Candidate> {
    let exports = ExportIndex::build(block, model);
    let mut collector = Collector::new(model, options, &exports);
    for statement in block.iter_statements() {
        Walk::visit_statement(statement, &mut collector);
        if let Statement::Assign(assignment) = statement {
            collector.track_global_assign(assignment);
        }
    }
    if let Some(last_statement) = block.get_last_statement() {
        Walk::visit_last_statement(last_statement, &mut collector);
    }
    collector.candidates
}

fn format_candidate_name(
    text: &str,
    kind: NameKind,
    options: &HeuristicOptions,
) -> Option<String> {
    let style = match kind {
        NameKind::Preformatted => return Some(text.to_owned()),
        NameKind::Service => match options.naming_style {
            NamingStyle::Conventional => NamingStyle::PascalCase,
            style => style,
        },
        NameKind::Default | NameKind::StdlibGlobal => match options.naming_style {
            NamingStyle::Conventional => NamingStyle::CamelCase,
            style => style,
        },
    };
    names::format_exact_text(text, style)
}

fn candidate_preferred_name(
    candidate: &Candidate,
    model: &SemanticModel,
    options: &HeuristicOptions,
) -> Option<String> {
    let name = format_candidate_name(&candidate.text, candidate.kind, options)?;
    if candidate.kind != NameKind::StdlibGlobal
        && exact::stdlib::is_stdlib_table_name(&name, model.dialect())
    {
        return None;
    }
    (name != ENVIRONMENT_NAME && is_valid_binding_identifier(&name)).then_some(name)
}

/// Suggests candidate identifier names for covered locals and callback
/// parameters using default options without modifying `block`.
pub fn suggest_names(
    block: &Block,
    model: &SemanticModel,
) -> Result<Vec<NameSuggestion>, HeuristicError> {
    suggest_names_with_options(block, model, &HeuristicOptions::default())
}

/// Like [`suggest_names`], with explicit options.
pub fn suggest_names_with_options(
    block: &Block,
    model: &SemanticModel,
    options: &HeuristicOptions,
) -> Result<Vec<NameSuggestion>, HeuristicError> {
    validate_identifiers(block, model)?;
    let candidates = collect(block, model, options);
    let mut suggestions = Vec::new();

    for candidate in candidates {
        let Some(preferred) = candidate_preferred_name(&candidate, model, options) else {
            continue;
        };
        if preferred == candidate.current_name {
            continue;
        }
        suggestions.push(NameSuggestion {
            symbol: candidate.symbol,
            current_name: candidate.current_name,
            suggested_name: preferred,
        });
    }

    Ok(suggestions)
}

/// Suggests a candidate identifier for a single symbol without modifying `block`.
pub fn suggest_symbol_name(
    block: &Block,
    model: &SemanticModel,
    symbol: SymbolId,
) -> Result<Option<String>, HeuristicError> {
    suggest_symbol_name_with_options(block, model, symbol, &HeuristicOptions::default())
}

/// Like [`suggest_symbol_name`], with explicit options.
pub fn suggest_symbol_name_with_options(
    block: &Block,
    model: &SemanticModel,
    symbol: SymbolId,
    options: &HeuristicOptions,
) -> Result<Option<String>, HeuristicError> {
    if model.symbols.get(symbol.index()).map(|info| info.id) != Some(symbol) {
        return Err(HeuristicError::UnknownSymbol);
    }
    validate_identifiers(block, model)?;

    let candidates = collect(block, model, options);
    let Some(candidate) = candidates
        .iter()
        .find(|candidate| candidate.symbol == symbol)
    else {
        return Ok(None);
    };
    let Some(preferred) = candidate_preferred_name(candidate, model, options) else {
        return Ok(None);
    };
    Ok((preferred != candidate.current_name).then_some(preferred))
}

#[cfg(test)]
mod test {
    use std::collections::HashMap;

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
    fn candidates_cover_closed_tables_and_exclude_open_constants_and_constructors() {
        let (block, model) = analyze_luau_with_tokens(
            r#"
                local a = math.floor
                local source: Model = nil
                local b = source:FindFirstChild("MaxHealth")
                local Players = game:GetService("Players")
                Players.PlayerAdded:Connect(function(p) print(p) end)
                local constant = math.huge
                local constructor = ffi.new
                return a, b, Players, constant, constructor
            "#,
        );
        let candidates = collect(&block, &model, &HeuristicOptions::default());
        let names: Vec<_> = candidates
            .iter()
            .map(|candidate| candidate.current_name.as_str())
            .collect();
        assert!(names.contains(&"a"), "{candidates:?}");
        assert!(names.contains(&"Players"), "{candidates:?}");
        assert!(names.contains(&"p"), "{candidates:?}");
        assert!(
            !names.contains(&"b")
                && !names.contains(&"constant")
                && !names.contains(&"constructor"),
            "open lookups, constants, and constructors must not produce candidates: {candidates:?}"
        );
    }

    #[test]
    fn immutable_local_guard_rejects_mutated_locals_across_all_rules() {
        for code in [
            "local a = workspace.CurrentCamera\na = other\nreturn a",
            "local a = game:GetService(\"Players\")\na = other\nreturn a",
            "local a = math.floor\na = other\nreturn a",
            "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Humanoid\")\na = other\nreturn a",
            "local function a() end\na = other\nreturn { HandleClick = a }",
            "local a = script\na = other\nreturn { Runner = a }",
        ] {
            let (block, model) = analyze_luau_with_tokens(code);
            let suggestions = suggest_names(&block, &model).expect("analysis succeeds");
            assert!(
                suggestions.is_empty(),
                "`{code}` must fail closed when mutated: {suggestions:?}"
            );
        }
    }

    #[test]
    fn pure_function_exports_enforce_dialect_stdlib_and_reserved_global_guards() {
        let dialect_probe = r#"
            local function a() end
            local function b() end
            local function c() end
            return { Package = a, Task = b, Load = c }
        "#;
        for (dialect, expected_a, expected_b, expected_c) in [
            (crate::Dialect::Luau, Some("package"), None, None),
            (crate::Dialect::Lua54, None, Some("task"), None),
            (crate::Dialect::Default, None, None, None),
        ] {
            let (block, model) = crate::Parser::default()
                .dialect(dialect)
                .parse_analyzed(dialect_probe)
                .expect("valid probe");
            let by_name: HashMap<_, _> = suggest_names(&block, &model)
                .expect("dialect stdlib guard must succeed")
                .into_iter()
                .map(|item| (item.current_name, item.suggested_name))
                .collect();
            assert_eq!(
                by_name.get("a").map(String::as_str),
                expected_a,
                "a in {dialect:?}"
            );
            assert_eq!(
                by_name.get("b").map(String::as_str),
                expected_b,
                "b in {dialect:?}"
            );
            assert_eq!(
                by_name.get("c").map(String::as_str),
                expected_c,
                "c in {dialect:?}"
            );
        }
    }

    #[test]
    fn single_symbol_suggestions_match_closed_tables_and_skip_open_lookups() {
        let (block, model) = analyze_luau_with_tokens(
            r#"
                local a = workspace:FindFirstChild("Boss")
                local b = game:GetService("Players")
                local c = math.floor
                return a, b, c
            "#,
        );
        assert_eq!(
            suggest_symbol_name(&block, &model, named(&model, "a"))
                .expect("single-symbol suggestion"),
            None
        );
        assert_eq!(
            suggest_symbol_name(&block, &model, named(&model, "b"))
                .expect("single-symbol suggestion"),
            Some("Players".to_owned())
        );
        assert_eq!(
            suggest_symbol_name(&block, &model, named(&model, "c"))
                .expect("single-symbol suggestion"),
            Some("floor".to_owned())
        );
    }
}
