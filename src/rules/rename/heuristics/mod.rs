//! Read-only heuristic identifier suggestion from syntax and semantic bindings.
//!
//! This pass is deterministic, never mutates the AST, and never checks naming
//! conflicts or rewrites bindings. Callers receive candidate names and apply
//! them through [`variables::rename_symbol`](super::variables::rename_symbol) or
//! [`variables::rename_symbol_with_options`](super::variables::rename_symbol_with_options).
//!
//! Candidates are stratified cleanly across three directories:
//! * `exact` matches closed language and Roblox engine specifications.
//! * `open` matches user-authored child names and non-API properties.
//! * `sanitize` validates open strings with a single pure-string vocabulary
//!   and n-gram decoder with zero AST/semantic imports.

mod chains;
mod context;
mod dependencies;
mod exact;
mod names;
mod open;
mod pipeline;
mod sanitize;
mod support;
mod tracker;

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::nodes::{
    is_valid_binding_identifier, AssignStatement, Block, Expression, FunctionCall, Prefix,
    Statement, Variable, VariableAssignment,
};
use crate::process::{ImmutableProcessor, ImmutableVisitor, Walk};
use crate::rules::rename::globals::ENVIRONMENT_NAME;
use crate::rules::rename::variables::{validate_identifiers, RenameError};
use crate::semantic::{SemanticModel, SymbolId, SymbolKind};

use self::context::UsageIndex;
use self::exact::callbacks::{self, CallbackMatch};
use self::exact::properties::match_expression as match_exact_property;
use self::open::properties::match_expression as match_open_property;
use self::tracker::{KnownInstance, Tracker};

pub use context::{extract_symbol_context, SymbolContextOptions, UnresolvedSymbolContext};
pub use dependencies::{classify_unresolved_bindings, BindingDependencies, DependentBinding};
pub use names::NamingStyle;
pub use pipeline::{
    rename_top_down_with_resolver, HybridRenameError, HybridRenameOptions, HybridRenameReport,
    RenameEvent, RenameSource,
};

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
    WeakRoot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CandidateOrigin {
    Exact,
    OpenString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PropertyMatch {
    pub(crate) receiver: SymbolId,
    pub(crate) property: String,
    pub(crate) exact: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Qualifier {
    Symbol(SymbolId),
    Text(String),
    ExactText(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QualifiedMatch {
    pub(crate) qualifier: Qualifier,
    pub(crate) base: String,
    pub(crate) origin: CandidateOrigin,
    pub(crate) bare_qualifiers: &'static [&'static str],
    pub(crate) rejected_qualifiers: &'static [&'static str],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChildLookupMatch {
    pub(crate) receiver: Option<SymbolId>,
    pub(crate) name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CandidateMatch {
    Plain {
        text: String,
        origin: CandidateOrigin,
        kind: NameKind,
    },
    Property(PropertyMatch),
    Qualified(QualifiedMatch),
    ChildLookup(ChildLookupMatch),
}

pub(crate) fn plain(text: String, origin: CandidateOrigin, kind: NameKind) -> CandidateMatch {
    CandidateMatch::Plain { text, origin, kind }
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
        self.match_plain_core(expression)
            .or_else(|| match_exact_property(self, expression).map(CandidateMatch::Property))
            .or_else(|| match_open_property(self, expression))
    }

    /// Formats a plain, qualified, or child-lookup match for chain-agreement checks.
    pub(crate) fn format_match(&self, candidate: &CandidateMatch) -> Option<String> {
        match candidate {
            CandidateMatch::Plain { text, origin, kind } => {
                format_candidate_name(text, *origin, *kind, self.options)
            }
            CandidateMatch::Qualified(qualified) => format_qualified_match(
                qualified,
                &HashMap::new(),
                &HashMap::new(),
                self.model,
                self.options,
            ),
            CandidateMatch::ChildLookup(child) => {
                format_child_lookup(child, &HashMap::new(), self.model, self.options)
            }
            CandidateMatch::Property(_) => None,
        }
    }

    fn match_plain_core(&self, expression: &Expression) -> Option<CandidateMatch> {
        self.match_custom(expression)
            .or_else(|| exact::match_plain(self, expression))
            .or_else(|| open::match_plain(self, expression))
    }

    fn match_custom(&self, expression: &Expression) -> Option<CandidateMatch> {
        for rule in &self.options.custom_rules {
            if rule.matches(self, expression) {
                return Some(plain(
                    rule.name.clone(),
                    CandidateOrigin::Exact,
                    NameKind::Default,
                ));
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
enum CandidateKind {
    Name {
        text: String,
        origin: CandidateOrigin,
        kind: NameKind,
    },
    Property(PropertyMatch),
    Qualified(QualifiedMatch),
    ChildLookup(ChildLookupMatch),
}

#[derive(Debug)]
struct Candidate {
    symbol: SymbolId,
    current_name: String,
    kind: CandidateKind,
}

struct Collector<'a> {
    model: &'a SemanticModel,
    options: &'a HeuristicOptions,
    usage_index: &'a UsageIndex,
    tracker: Tracker<'a>,
    seen: HashSet<SymbolId>,
    candidates: Vec<Candidate>,
}

impl<'a> Collector<'a> {
    fn new(
        model: &'a SemanticModel,
        options: &'a HeuristicOptions,
        usage_index: &'a UsageIndex,
    ) -> Self {
        Self {
            model,
            options,
            usage_index,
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

    fn push_candidate(
        &mut self,
        symbol: SymbolId,
        text: String,
        origin: CandidateOrigin,
        kind: NameKind,
    ) {
        if !self.seen.insert(symbol) {
            return;
        }
        let current_name = self.model.symbol(symbol).name.clone();
        self.candidates.push(Candidate {
            symbol,
            current_name,
            kind: CandidateKind::Name { text, origin, kind },
        });
    }

    fn push_property_candidate(&mut self, symbol: SymbolId, property: PropertyMatch) {
        if !self.seen.insert(symbol) {
            return;
        }
        let current_name = self.model.symbol(symbol).name.clone();
        self.candidates.push(Candidate {
            symbol,
            current_name,
            kind: CandidateKind::Property(property),
        });
    }

    fn push_qualified_candidate(&mut self, symbol: SymbolId, qualified: QualifiedMatch) {
        if !self.seen.insert(symbol) {
            return;
        }
        let current_name = self.model.symbol(symbol).name.clone();
        self.candidates.push(Candidate {
            symbol,
            current_name,
            kind: CandidateKind::Qualified(qualified),
        });
    }

    fn push_child_lookup_candidate(&mut self, symbol: SymbolId, child: ChildLookupMatch) {
        if !self.seen.insert(symbol) {
            return;
        }
        let current_name = self.model.symbol(symbol).name.clone();
        self.candidates.push(Candidate {
            symbol,
            current_name,
            kind: CandidateKind::ChildLookup(child),
        });
    }

    fn inferred_immutable_export(&self, symbol: SymbolId) -> Option<String> {
        if self.model.try_is_immutable(symbol) != Some(true) {
            return None;
        }
        self.usage_index
            .inferred_export_name(symbol, self.model, self.options)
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
            let matched = {
                let context = self.context();
                context.match_candidate(value)
            };
            match matched {
                Some(CandidateMatch::Plain {
                    text,
                    origin,
                    kind: NameKind::WeakRoot,
                }) => {
                    if let Some(export_name) = self.inferred_immutable_export(symbol) {
                        self.push_candidate(
                            symbol,
                            export_name,
                            CandidateOrigin::Exact,
                            NameKind::Default,
                        );
                    } else {
                        let existing = &self.model.symbol(symbol).name;
                        if existing == &text || !is_descriptive_existing_name(existing) {
                            self.push_candidate(symbol, text, origin, NameKind::WeakRoot);
                        }
                    }
                }
                Some(CandidateMatch::Plain { text, origin, kind }) => {
                    self.push_candidate(symbol, text, origin, kind);
                }
                Some(CandidateMatch::Property(property)) => {
                    self.push_property_candidate(symbol, property);
                }
                Some(CandidateMatch::Qualified(qualified)) => {
                    self.push_qualified_candidate(symbol, qualified);
                }
                Some(CandidateMatch::ChildLookup(child)) => {
                    self.push_child_lookup_candidate(symbol, child);
                }
                None => {
                    if let Some(export_name) = self.inferred_immutable_export(symbol) {
                        self.push_candidate(
                            symbol,
                            export_name,
                            CandidateOrigin::Exact,
                            NameKind::Default,
                        );
                    }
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
        if !self.eligible(symbol) {
            return;
        }
        if let Some(export_name) = self.inferred_immutable_export(symbol) {
            self.push_candidate(
                symbol,
                export_name,
                CandidateOrigin::Exact,
                NameKind::Default,
            );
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

        self.push_candidate(
            symbol,
            role.to_owned(),
            CandidateOrigin::Exact,
            NameKind::Default,
        );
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
            self.push_candidate(
                callback.symbol,
                callback.text,
                CandidateOrigin::Exact,
                NameKind::Default,
            );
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

fn is_descriptive_existing_name(name: &str) -> bool {
    name.len() >= 4 && names::clean_receiver(name)
}

fn collect(block: &Block, model: &SemanticModel, options: &HeuristicOptions) -> Vec<Candidate> {
    let usage_index = UsageIndex::build(block, model);
    let mut collector = Collector::new(model, options, &usage_index);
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

pub(crate) const GENERIC_ENTITY_QUALIFIERS: &[&str] = &[
    "char",
    "character",
    "game",
    "humanoid",
    "instance",
    "localplayer",
    "model",
    "origin",
    "parent",
    "part",
    "player",
    "position",
    "ray",
    "root",
    "script",
    "starterplayer",
    "workspace",
];

fn format_qualified_match(
    qualified: &QualifiedMatch,
    suggested: &HashMap<SymbolId, String>,
    exact_receivers: &HashMap<SymbolId, String>,
    model: &SemanticModel,
    options: &HeuristicOptions,
) -> Option<String> {
    let base_exact = qualified.origin == CandidateOrigin::Exact;
    let style = compound_style(options);

    let (qualifier_name, qualifier_exact) = match &qualified.qualifier {
        Qualifier::ExactText(text) => ((*text).to_owned(), true),
        Qualifier::Text(text) => (text.clone(), false),
        Qualifier::Symbol(symbol) => {
            let name = suggested
                .get(symbol)
                .cloned()
                .unwrap_or_else(|| model.symbol(*symbol).name.clone());
            let exact = exact_receivers
                .get(symbol)
                .is_some_and(|exact| name == exact.as_str());
            (name, exact)
        }
    };

    let lower = qualifier_name.to_ascii_lowercase();
    if qualified.bare_qualifiers.contains(&lower.as_str()) {
        return format_candidate_name(
            &qualified.base,
            qualified.origin,
            NameKind::Default,
            options,
        );
    }

    if !matches!(qualified.qualifier, Qualifier::ExactText(_))
        && (qualifier_name.len() < 3 || qualified.rejected_qualifiers.contains(&lower.as_str()))
    {
        return None;
    }

    names::format_property_compound(
        &qualifier_name,
        qualifier_exact,
        &qualified.base,
        base_exact,
        style,
    )
}

fn compound_style(options: &HeuristicOptions) -> NamingStyle {
    match options.naming_style {
        NamingStyle::Conventional => NamingStyle::CamelCase,
        style => style,
    }
}

fn format_candidate_name(
    text: &str,
    origin: CandidateOrigin,
    kind: NameKind,
    options: &HeuristicOptions,
) -> Option<String> {
    let style = match kind {
        NameKind::Service => match options.naming_style {
            NamingStyle::Conventional => NamingStyle::PascalCase,
            style => style,
        },
        NameKind::Default | NameKind::StdlibGlobal | NameKind::WeakRoot => {
            match options.naming_style {
                NamingStyle::Conventional => NamingStyle::CamelCase,
                style => style,
            }
        }
    };
    match origin {
        CandidateOrigin::Exact => names::format_exact_text(text, style),
        CandidateOrigin::OpenString => names::format_text(text, style),
    }
}

fn is_exact_candidate(candidate: &Candidate) -> bool {
    matches!(
        &candidate.kind,
        CandidateKind::Name {
            origin: CandidateOrigin::Exact,
            ..
        } | CandidateKind::Qualified(QualifiedMatch {
            origin: CandidateOrigin::Exact,
            ..
        })
    )
}

fn exact_receiver_names(
    candidates: &[Candidate],
    model: &SemanticModel,
    options: &HeuristicOptions,
) -> HashMap<SymbolId, String> {
    let empty = HashMap::new();
    let mut exact_receivers = HashMap::new();
    for candidate in candidates {
        if !is_exact_candidate(candidate) {
            continue;
        }
        if let Some(name) =
            candidate_preferred_name(candidate, &empty, &exact_receivers, model, options)
        {
            exact_receivers.insert(candidate.symbol, name);
        }
    }
    exact_receivers
}

fn format_child_lookup(
    child: &ChildLookupMatch,
    suggested: &HashMap<SymbolId, String>,
    model: &SemanticModel,
    options: &HeuristicOptions,
) -> Option<String> {
    let formatted = format_candidate_name(
        &child.name,
        CandidateOrigin::OpenString,
        NameKind::Default,
        options,
    )?;
    if let Some(receiver) = child.receiver {
        let receiver_name = suggested
            .get(&receiver)
            .cloned()
            .unwrap_or_else(|| model.symbol(receiver).name.clone());
        if formatted.eq_ignore_ascii_case(&receiver_name) {
            return None;
        }
    }
    Some(formatted)
}

fn candidate_preferred_name(
    candidate: &Candidate,
    suggested: &HashMap<SymbolId, String>,
    exact_receivers: &HashMap<SymbolId, String>,
    model: &SemanticModel,
    options: &HeuristicOptions,
) -> Option<String> {
    let name = match &candidate.kind {
        CandidateKind::Name { text, origin, kind } => {
            format_candidate_name(text, *origin, *kind, options)?
        }
        CandidateKind::Property(property) => {
            let receiver_name = suggested
                .get(&property.receiver)
                .cloned()
                .unwrap_or_else(|| model.symbol(property.receiver).name.clone());
            let receiver_exact = exact_receivers
                .get(&property.receiver)
                .is_some_and(|exact| receiver_name == exact.as_str());
            if !receiver_exact && receiver_name.len() < 3 {
                return None;
            }
            names::format_property_compound(
                &receiver_name,
                receiver_exact,
                &property.property,
                property.exact,
                compound_style(options),
            )?
        }
        CandidateKind::Qualified(qualified) => {
            format_qualified_match(qualified, suggested, exact_receivers, model, options)?
        }
        CandidateKind::ChildLookup(child) => format_child_lookup(child, suggested, model, options)?,
    };
    let is_stdlib_global = matches!(
        &candidate.kind,
        CandidateKind::Name {
            kind: NameKind::StdlibGlobal,
            ..
        }
    );
    if !is_stdlib_global && exact::stdlib::is_stdlib_table_name(&name, model.dialect()) {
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
    let mut exact_receivers = HashMap::new();
    let mut suggested_by_symbol = HashMap::new();
    let mut suggestions = Vec::new();

    for candidate in candidates {
        let Some(preferred) = candidate_preferred_name(
            &candidate,
            &suggested_by_symbol,
            &exact_receivers,
            model,
            options,
        ) else {
            continue;
        };
        if is_exact_candidate(&candidate) {
            exact_receivers.insert(candidate.symbol, preferred.clone());
        }
        if preferred == candidate.current_name {
            continue;
        }
        suggested_by_symbol.insert(candidate.symbol, preferred.clone());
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
    let exact_receivers = exact_receiver_names(&candidates, model, options);
    let Some(candidate) = candidates
        .iter()
        .find(|candidate| candidate.symbol == symbol)
    else {
        return Ok(None);
    };
    let Some(preferred) =
        candidate_preferred_name(candidate, &HashMap::new(), &exact_receivers, model, options)
    else {
        return Ok(None);
    };
    Ok((preferred != candidate.current_name).then_some(preferred))
}

pub(crate) fn resolved_symbol_set(
    block: &Block,
    model: &SemanticModel,
    options: &HeuristicOptions,
) -> HashSet<SymbolId> {
    let candidates = collect(block, model, options);
    let mut exact_receivers = HashMap::new();
    let mut suggested_by_symbol = HashMap::new();
    let mut resolved = HashSet::new();

    for candidate in candidates {
        let Some(preferred) = candidate_preferred_name(
            &candidate,
            &suggested_by_symbol,
            &exact_receivers,
            model,
            options,
        ) else {
            continue;
        };
        if is_exact_candidate(&candidate) {
            exact_receivers.insert(candidate.symbol, preferred.clone());
        }
        resolved.insert(candidate.symbol);
        if preferred != candidate.current_name {
            suggested_by_symbol.insert(candidate.symbol, preferred);
        }
    }

    resolved
}

pub(crate) fn suggest_symbol_candidate(
    block: &Block,
    model: &SemanticModel,
    symbol: SymbolId,
    options: &HeuristicOptions,
) -> Result<Option<(String, bool)>, HeuristicError> {
    if model.symbols.get(symbol.index()).map(|info| info.id) != Some(symbol) {
        return Err(HeuristicError::UnknownSymbol);
    }
    validate_identifiers(block, model)?;

    let candidates = collect(block, model, options);
    let exact_receivers = exact_receiver_names(&candidates, model, options);
    let Some(candidate) = candidates
        .iter()
        .find(|candidate| candidate.symbol == symbol)
    else {
        return Ok(None);
    };
    let Some(preferred) =
        candidate_preferred_name(candidate, &HashMap::new(), &exact_receivers, model, options)
    else {
        return Ok(None);
    };
    let is_weak = matches!(
        &candidate.kind,
        CandidateKind::Name {
            kind: NameKind::WeakRoot,
            ..
        }
    );
    Ok(Some((preferred, is_weak)))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn origin(candidate: &Candidate) -> CandidateOrigin {
        match &candidate.kind {
            CandidateKind::Name { origin, .. } => *origin,
            CandidateKind::Property(property) => {
                if property.exact {
                    CandidateOrigin::Exact
                } else {
                    CandidateOrigin::OpenString
                }
            }
            CandidateKind::Qualified(qualified) => qualified.origin,
            CandidateKind::ChildLookup(_) => CandidateOrigin::OpenString,
        }
    }

    fn named(model: &SemanticModel, name: &str) -> SymbolId {
        model
            .symbols
            .iter()
            .find(|symbol| symbol.name == name)
            .unwrap_or_else(|| panic!("no symbol named `{name}`"))
            .id
    }

    #[test]
    fn candidates_record_exact_and_open_string_origins() {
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
        let origins: Vec<_> = candidates.iter().map(origin).collect();
        assert!(origins.contains(&CandidateOrigin::Exact), "{candidates:?}");
        assert!(
            origins.contains(&CandidateOrigin::OpenString),
            "{candidates:?}"
        );
        assert!(
            candidates
                .iter()
                .all(|candidate| candidate.current_name != "constant"
                    && candidate.current_name != "constructor"),
            "constants and constructors must not produce candidates: {candidates:?}"
        );
    }

    #[test]
    fn exact_receivers_reject_obfuscated_open_properties() {
        let (block, model) = analyze_luau_with_tokens(
            r#"
                local model = workspace:FindFirstChildOfClass("Model")
                local badModel = model.faiwtlwexu
                local ixp = game:GetService("IXPService")
                local badIxp = ixp.XtpConfig
                local gui = workspace:FindFirstChildOfClass("BillboardGui")
                local goodGui = gui.Adornee
                return badModel, badIxp, goodGui
            "#,
        );
        let suggestions = suggest_names(&block, &model).expect("analysis succeeds");
        let by_name: HashMap<_, _> = suggestions
            .into_iter()
            .map(|item| (item.current_name, item.suggested_name))
            .collect();
        assert!(!by_name.contains_key("badModel"), "{by_name:?}");
        assert!(!by_name.contains_key("badIxp"), "{by_name:?}");
        assert_eq!(
            by_name.get("goodGui").map(String::as_str),
            Some("billboardGuiAdornee")
        );
    }

    #[test]
    fn single_symbol_exact_receivers_require_their_finalized_name() {
        let (block, model) = analyze_luau_with_tokens(
            r#"
                local a = workspace:FindFirstChildOfClass("BillboardGui")
                local b = a.Adornee
                local IXPService = game:GetService("IXPService")
                local c = IXPService.Adornee
                local source = workspace:FindFirstChild("Boss")
                local d = source.Health
                return a, b, IXPService, c, source, d
            "#,
        );
        let b = named(&model, "b");
        let c = named(&model, "c");
        let d = named(&model, "d");

        assert_eq!(
            suggest_symbol_name(&block, &model, b).expect("single-symbol suggestion"),
            None,
            "an unrenamed non-exact receiver must not be exempted"
        );
        assert_eq!(
            suggest_symbol_name(&block, &model, c).expect("single-symbol suggestion"),
            Some("ixpServiceAdornee".to_owned())
        );
        assert_eq!(
            suggest_symbol_name(&block, &model, d).expect("single-symbol suggestion"),
            Some("sourceHealth".to_owned())
        );
    }

    #[test]
    fn chained_qualified_exact_receivers_dialect_stdlib_guards_and_mutable_roots() {
        let chained = r#"
            local v0 = game:GetService("IXPService")
            local v1 = v0:FindFirstChildOfClass("Folder")
            local v2 = v1.Adornee
            return v2
        "#;
        let (block, model) = analyze_luau_with_tokens(chained);
        let by_name: HashMap<_, _> = suggest_names(&block, &model)
            .expect("chained exact receivers must suggest")
            .into_iter()
            .map(|item| (item.current_name, item.suggested_name))
            .collect();
        assert_eq!(
            by_name.get("v1").map(String::as_str),
            Some("ixpServiceFolder")
        );
        assert_eq!(
            by_name.get("v2").map(String::as_str),
            Some("ixpServiceFolderAdornee")
        );

        let finalized = r#"
            local IXPService = game:GetService("IXPService")
            local ixpServiceFolder = IXPService:FindFirstChildOfClass("Folder")
            local v2 = ixpServiceFolder.Adornee
            return v2
        "#;
        let (block, model) = analyze_luau_with_tokens(finalized);
        assert_eq!(
            suggest_symbol_name(&block, &model, named(&model, "v2"))
                .expect("single-symbol chained exact receiver"),
            Some("ixpServiceFolderAdornee".to_owned())
        );

        let mutable_root = r#"
            local v0 = script
            v0 = other
            return { Runner = v0 }
        "#;
        let (block, model) = analyze_luau_with_tokens(mutable_root);
        let by_name: HashMap<_, _> = suggest_names(&block, &model)
            .expect("mutable root must suggest")
            .into_iter()
            .map(|item| (item.current_name, item.suggested_name))
            .collect();
        assert_eq!(by_name.get("v0").map(String::as_str), Some("script"));

        let dialect_probe = r#"
            local rs = game:GetService("ReplicatedStorage")
            local a = rs:WaitForChild("Package")
            local b = rs:WaitForChild("Task")
            return a, b
        "#;
        for (dialect, expected_a, expected_b) in [
            (crate::Dialect::Luau, Some("package"), None),
            (crate::Dialect::Lua54, None, Some("task")),
            (crate::Dialect::Default, None, None),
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
        }
    }
}
