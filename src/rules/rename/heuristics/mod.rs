//! Heuristic naming from syntax and semantic bindings.
//!
//! The pass is deterministic and never judges the current left-hand-side name.
//! It matches covered Lua/Luau syntax patterns, extracts a candidate, then
//! delegates every safety decision to the existing
//! [`variables`](super::variables) and [`conflicts`](super::conflicts) proofs.
//! Open user strings pass through the pure [`sanitize`](super::sanitize)
//! pipeline and scored vocabulary decoder before formatting. Exact candidates
//! from audited closed catalogs bypass that evidence gate and are formatted
//! directly. Each candidate records which provenance supplied it.

mod callbacks;
mod catalog;
mod chains;
mod getters;
mod lookups;
mod names;
mod properties;
mod requires;
mod services;
mod stdlib;
mod support;
mod tracker;

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::modules::{require_naming_aliases, RequireNamingAliases};
use crate::nodes::{
    is_valid_binding_identifier, Arguments, Block, Expression, FunctionCall, Prefix, Statement,
    VariableAssignment,
};
use crate::process::{ImmutableProcessor, ImmutableVisitor, Walk};
use crate::rules::rename::conflicts::RenamePlanCache;
use crate::rules::rename::globals::ENVIRONMENT_NAME;
use crate::rules::rename::variables::{apply_renames, validate_identifiers, RenameError};
use crate::semantic::{SemanticModel, SymbolId, SymbolKind};

use self::tracker::{KnownInstance, Tracker};

pub use names::NamingStyle;

/// What to do when a suggested identifier is already visible.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConflictPolicy {
    /// Append the first free numeric suffix.
    #[default]
    AutoSuffix,
    /// Leave the symbol unchanged.
    Skip,
}

/// A caller-defined pattern that takes precedence over the built-in rules.
///
/// A rule matches a call method (`receiver:member(...)`) or a field read
/// (`receiver.member`). When `receiver` is set, it must name the immutable root
/// global (for example `"game"` or `"math"`). The extracted `name` is still
/// tokenized, formatted and conflict-checked exactly like a built-in candidate.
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

/// Options controlling heuristic naming.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeuristicRenameOptions {
    /// Style for services, properties, getters and callback parameters.
    pub naming_style: NamingStyle,
    /// Style for `require(...)` module stems.
    pub module_style: NamingStyle,
    /// Behaviour when the preferred name conflicts.
    pub conflict_policy: ConflictPolicy,
    /// Additional names that generated candidates must avoid.
    pub reserved_names: Vec<String>,
    /// Caller-defined patterns checked before the built-in catalog.
    pub custom_rules: Vec<CustomHeuristicRule>,
}

impl Default for HeuristicRenameOptions {
    fn default() -> Self {
        Self {
            naming_style: NamingStyle::Conventional,
            module_style: NamingStyle::Preserve,
            conflict_policy: ConflictPolicy::AutoSuffix,
            reserved_names: Vec::new(),
            custom_rules: Vec::new(),
        }
    }
}

/// One applied heuristic rename.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeuristicRename {
    /// The renamed binding.
    pub symbol: SymbolId,
    /// The source name.
    pub old_name: String,
    /// The new name.
    pub new_name: String,
}

/// The renames applied by a whole-file heuristic pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeuristicRenameReport {
    /// Applied renames in source order.
    pub renames: Vec<HeuristicRename>,
}

impl HeuristicRenameReport {
    /// Returns the number of applied renames.
    pub fn len(&self) -> usize {
        self.renames.len()
    }

    /// Returns the number of applied renames.
    pub fn count(&self) -> usize {
        self.renames.len()
    }

    /// Returns whether no rename was applied.
    pub fn is_empty(&self) -> bool {
        self.renames.is_empty()
    }
}

/// An error produced by heuristic renaming.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeuristicRenameError {
    /// The tree does not match the model: an identifier is unbound.
    UnresolvedIdentifier {
        /// The unbound identifier.
        name: String,
    },
    /// The requested single-symbol target is not part of the model.
    UnknownSymbol,
}

impl HeuristicRenameError {
    /// Returns a stable machine-readable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnresolvedIdentifier { .. } => "heuristic-renaming/unresolved-identifier",
            Self::UnknownSymbol => "heuristic-renaming/unknown-symbol",
        }
    }
}

impl fmt::Display for HeuristicRenameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnresolvedIdentifier { name } => {
                write!(f, "identifier `{name}` is not bound in the semantic model")
            }
            Self::UnknownSymbol => write!(f, "the symbol is not in the model"),
        }
    }
}

impl std::error::Error for HeuristicRenameError {}

impl From<RenameError> for HeuristicRenameError {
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
    Module,
}

/// Where a candidate's source text came from.
///
/// `Exact` means a closed specification fixed the role and spelling (callback
/// parameter names, getter names, iterator roles, audited service/class and
/// standard-library catalogs, or caller-defined rules). Exact text bypasses the
/// open-string sanitizer and lexicon. `OpenString` means the text is a
/// user-supplied child, attribute, property, or module path that must earn
/// acceptance from the pure sanitizer and scored vocabulary decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CandidateOrigin {
    Exact,
    OpenString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CandidateMatch {
    Plain {
        text: String,
        origin: CandidateOrigin,
        kind: NameKind,
    },
    Property(properties::PropertyMatch),
}

pub(crate) fn plain(text: String, origin: CandidateOrigin, kind: NameKind) -> CandidateMatch {
    CandidateMatch::Plain { text, origin, kind }
}

pub(crate) struct MatchContext<'a, 'm> {
    pub(crate) model: &'m SemanticModel,
    pub(crate) tracker: &'a Tracker<'m>,
    pub(crate) options: &'a HeuristicRenameOptions,
    pub(crate) require_aliases: &'a RequireNamingAliases,
}

impl MatchContext<'_, '_> {
    pub(crate) fn match_candidate(&self, expression: &Expression) -> Option<CandidateMatch> {
        let expression = support::unwrap_expression(expression);
        self.match_plain_core(expression)
            .or_else(|| {
                properties::match_expression(self, expression).map(CandidateMatch::Property)
            })
            .or_else(|| chains::match_expression(self, expression))
    }

    /// Formats a plain match for chain-agreement checks.
    pub(crate) fn format_match(&self, candidate: &CandidateMatch) -> Option<String> {
        match candidate {
            CandidateMatch::Plain { text, origin, kind } => {
                format_candidate_name(text, *origin, *kind, self.options)
            }
            CandidateMatch::Property(_) => None,
        }
    }

    fn match_plain_core(&self, expression: &Expression) -> Option<CandidateMatch> {
        self.match_custom(expression)
            .or_else(|| services::match_expression(self, expression))
            .or_else(|| lookups::match_expression(self, expression))
            .or_else(|| requires::match_expression(self, expression))
            .or_else(|| getters::match_expression(self, expression))
            .or_else(|| stdlib::match_expression(self, expression))
    }

    /// Matches one branch of an `or` chain without formatting a compound name.
    ///
    /// Keeping the receiver [`SymbolId`] lets the chain preserve its metadata
    /// until the plan resolves the receiver's finalized name.
    pub(crate) fn match_core_candidate(&self, expression: &Expression) -> Option<CandidateMatch> {
        let expression = support::unwrap_expression(expression);
        self.match_plain_core(expression).or_else(|| {
            properties::match_expression(self, expression).map(CandidateMatch::Property)
        })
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
        let (member, prefix) = match support::unwrap_expression(expression) {
            Expression::Call(call) => {
                let Some((method, prefix)) = support::method_call_parts(call) else {
                    return false;
                };
                (method.get_name(), prefix)
            }
            Expression::Field(field) => (field.get_field().get_name(), field.get_prefix()),
            _ => return false,
        };
        if member != &self.member {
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
    Property {
        receiver: SymbolId,
        property: String,
        exact: bool,
    },
}

#[derive(Debug)]
struct Candidate {
    symbol: SymbolId,
    old_name: String,
    kind: CandidateKind,
}

struct Collector<'a> {
    model: &'a SemanticModel,
    options: &'a HeuristicRenameOptions,
    aliases: RequireNamingAliases,
    tracker: Tracker<'a>,
    seen: HashSet<SymbolId>,
    candidates: Vec<Candidate>,
}

impl<'a> Collector<'a> {
    fn new(
        model: &'a SemanticModel,
        options: &'a HeuristicRenameOptions,
        aliases: RequireNamingAliases,
    ) -> Self {
        Self {
            model,
            options,
            aliases,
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
            require_aliases: &self.aliases,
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
        let old_name = self.model.symbol(symbol).name.clone();
        self.candidates.push(Candidate {
            symbol,
            old_name,
            kind: CandidateKind::Name { text, origin, kind },
        });
    }

    fn push_property_candidate(
        &mut self,
        symbol: SymbolId,
        receiver: SymbolId,
        property: String,
        exact: bool,
    ) {
        if !self.seen.insert(symbol) {
            return;
        }
        let old_name = self.model.symbol(symbol).name.clone();
        self.candidates.push(Candidate {
            symbol,
            old_name,
            kind: CandidateKind::Property {
                receiver,
                property,
                exact,
            },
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
            let matched = {
                let context = self.context();
                context.match_candidate(value)
            };
            match matched {
                Some(CandidateMatch::Plain { text, origin, kind }) => {
                    self.push_candidate(symbol, text, origin, kind);
                }
                Some(CandidateMatch::Property(property)) => {
                    self.push_property_candidate(
                        symbol,
                        property.receiver,
                        property.property,
                        property.exact,
                    );
                }
                None => {}
            }
            if let Some(instance) = inferred {
                self.tracker.track(symbol, instance);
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
        let identifier = *second;
        let Some(symbol) = self.model.resolve_identifier(identifier) else {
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
            "GetPlayers" if receiver.is_service("Players") => Some("player"),
            "GetChildren" if receiver.is_service("Players") => Some("player"),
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
            let inner = first_argument(call)?;
            return self.iterator_call(inner);
        }
        Some(call)
    }

    fn collect_callbacks(&mut self, matches: Vec<callbacks::CallbackMatch>) {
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
            Statement::GenericFor(statement) => self.collect_generic_for(statement),
            Statement::Assign(assignment) => {
                let matches = {
                    let context = self.context();
                    callbacks::match_assign(&context, assignment)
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

fn first_argument(call: &FunctionCall) -> Option<&Expression> {
    match call.get_arguments() {
        Arguments::Tuple(tuple) => tuple.iter_values().next(),
        Arguments::String(_) | Arguments::Table(_) => None,
    }
}

fn collect(
    block: &Block,
    model: &SemanticModel,
    options: &HeuristicRenameOptions,
) -> Vec<Candidate> {
    let aliases = require_naming_aliases(block, model);
    let mut collector = Collector::new(model, options, aliases);
    Walk::visit_block(block, &mut collector);
    collector.candidates
}

const MAX_SUFFIX: usize = 100;

fn build_plan(
    block: &Block,
    model: &SemanticModel,
    options: &HeuristicRenameOptions,
    candidates: &[Candidate],
) -> HashMap<SymbolId, String> {
    let mut plan = HashMap::new();
    let mut cache = RenamePlanCache::new(block, model);
    let exact_symbols = exact_candidate_symbols(candidates);

    for candidate in candidates {
        let Some(preferred) =
            candidate_preferred_name(candidate, &plan, &exact_symbols, model, options)
        else {
            continue;
        };
        if preferred == candidate.old_name {
            continue;
        }
        if let Some(name) =
            resolve_candidate_name(&mut cache, model, options, candidate, &preferred, &plan)
        {
            plan.insert(candidate.symbol, name);
        }
    }
    plan
}

fn compound_style(options: &HeuristicRenameOptions) -> NamingStyle {
    match options.naming_style {
        NamingStyle::Conventional => NamingStyle::CamelCase,
        style => style,
    }
}

fn compound_name(
    options: &HeuristicRenameOptions,
    receiver: &str,
    property: &str,
) -> Option<String> {
    names::format_compound(receiver, property, compound_style(options))
}

fn compound_name_exact(
    options: &HeuristicRenameOptions,
    receiver: &str,
    property: &str,
) -> Option<String> {
    names::format_compound_exact(receiver, property, compound_style(options))
}

fn compound_name_exact_property(
    options: &HeuristicRenameOptions,
    receiver: &str,
    property: &str,
) -> Option<String> {
    names::format_compound_exact_property(receiver, property, compound_style(options))
}

fn format_candidate_name(
    text: &str,
    origin: CandidateOrigin,
    kind: NameKind,
    options: &HeuristicRenameOptions,
) -> Option<String> {
    let style = match kind {
        NameKind::Module => match options.module_style {
            NamingStyle::Conventional => NamingStyle::Preserve,
            style => style,
        },
        NameKind::Service => match options.naming_style {
            NamingStyle::Conventional => NamingStyle::PascalCase,
            style => style,
        },
        NameKind::Default => match options.naming_style {
            NamingStyle::Conventional => NamingStyle::CamelCase,
            style => style,
        },
    };
    match origin {
        CandidateOrigin::Exact => names::format_exact_text(text, style),
        CandidateOrigin::OpenString => names::format_text(text, style),
    }
}

fn exact_candidate_symbols(candidates: &[Candidate]) -> HashSet<SymbolId> {
    candidates
        .iter()
        .filter_map(|candidate| match &candidate.kind {
            CandidateKind::Name {
                origin: CandidateOrigin::Exact,
                ..
            } => Some(candidate.symbol),
            CandidateKind::Property { exact: true, .. } => Some(candidate.symbol),
            _ => None,
        })
        .collect()
}

/// Computes a candidate's final preferred name from the receiver's finalized
/// name in `plan`, or its unchanged name when no rename was planned.
fn candidate_preferred_name(
    candidate: &Candidate,
    plan: &HashMap<SymbolId, String>,
    exact_symbols: &HashSet<SymbolId>,
    model: &SemanticModel,
    options: &HeuristicRenameOptions,
) -> Option<String> {
    match &candidate.kind {
        CandidateKind::Name { text, origin, kind } => {
            format_candidate_name(text, *origin, *kind, options)
        }
        CandidateKind::Property {
            receiver,
            property,
            exact,
        } => {
            let receiver_name = plan
                .get(receiver)
                .cloned()
                .unwrap_or_else(|| model.symbol(*receiver).name.clone());
            if exact_symbols.contains(receiver) {
                return compound_name_exact(options, &receiver_name, property);
            }
            if *exact {
                return compound_name_exact_property(options, &receiver_name, property);
            }
            if !names::clean_receiver(&receiver_name) {
                return None;
            }
            compound_name(options, &receiver_name, property)
        }
    }
}

/// Resolves one candidate against `plan` and the symbols that stay fixed.
///
/// `plan` is empty for a single-symbol operation, so only other symbols' actual
/// unchanged names participate. A whole-file plan passes the names already
/// assigned to earlier candidates.
fn resolve_candidate_name(
    cache: &mut RenamePlanCache<'_>,
    model: &SemanticModel,
    options: &HeuristicRenameOptions,
    candidate: &Candidate,
    preferred_name: &str,
    plan: &HashMap<SymbolId, String>,
) -> Option<String> {
    if preferred_name == ENVIRONMENT_NAME {
        return None;
    }
    for suffix in 1..=MAX_SUFFIX {
        let attempt = if suffix == 1 {
            preferred_name.to_owned()
        } else {
            format!("{}_{}", preferred_name, suffix)
        };
        if attempt == ENVIRONMENT_NAME
            || !is_valid_binding_identifier(&attempt)
            || attempt == candidate.old_name
        {
            break;
        }
        if options
            .reserved_names
            .iter()
            .any(|reserved| reserved == &attempt)
        {
            if options.conflict_policy == ConflictPolicy::Skip {
                break;
            }
            continue;
        }
        if !conflicts(cache, model, candidate.symbol, &attempt, plan) {
            return Some(attempt);
        }
        if options.conflict_policy == ConflictPolicy::Skip {
            break;
        }
    }
    None
}

fn conflicts(
    cache: &mut RenamePlanCache<'_>,
    model: &SemanticModel,
    symbol: SymbolId,
    name: &str,
    plan: &HashMap<SymbolId, String>,
) -> bool {
    let mut targets = Vec::new();
    let mut globals = Vec::new();
    for candidate in &model.symbols {
        if candidate.id == symbol {
            continue;
        }
        if candidate.kind == SymbolKind::Global {
            if candidate.name == name {
                globals.push(candidate.id);
            }
        } else {
            let effective = plan
                .get(&candidate.id)
                .map_or(candidate.name.as_str(), String::as_str);
            if effective == name {
                targets.push(candidate.id);
            }
        }
    }
    cache.conflict_in_plan(symbol, &targets, &globals)
}

/// Renames covered locals and callback parameters using default options.
pub fn rename_by_heuristics(
    block: &mut Block,
    model: &SemanticModel,
) -> Result<HeuristicRenameReport, HeuristicRenameError> {
    rename_by_heuristics_with_options(block, model, &HeuristicRenameOptions::default())
}

/// Like [`rename_by_heuristics`], with explicit options.
pub fn rename_by_heuristics_with_options(
    block: &mut Block,
    model: &SemanticModel,
    options: &HeuristicRenameOptions,
) -> Result<HeuristicRenameReport, HeuristicRenameError> {
    validate_identifiers(block, model)?;
    let candidates = collect(block, model, options);
    let plan = build_plan(block, model, options, &candidates);
    if plan.is_empty() {
        return Ok(HeuristicRenameReport::default());
    }

    apply_renames(block, model, &plan)?;
    let renames = candidates
        .iter()
        .filter_map(|candidate| {
            plan.get(&candidate.symbol).map(|new_name| HeuristicRename {
                symbol: candidate.symbol,
                old_name: candidate.old_name.clone(),
                new_name: new_name.clone(),
            })
        })
        .collect();
    Ok(HeuristicRenameReport { renames })
}

/// Previews the name a single symbol would receive.
pub fn preview_symbol_by_heuristics(
    block: &Block,
    model: &SemanticModel,
    symbol: SymbolId,
) -> Result<Option<String>, HeuristicRenameError> {
    preview_symbol_by_heuristics_with_options(
        block,
        model,
        symbol,
        &HeuristicRenameOptions::default(),
    )
}

/// Like [`preview_symbol_by_heuristics`], with explicit options.
pub fn preview_symbol_by_heuristics_with_options(
    block: &Block,
    model: &SemanticModel,
    symbol: SymbolId,
    options: &HeuristicRenameOptions,
) -> Result<Option<String>, HeuristicRenameError> {
    if model.symbols.get(symbol.index()).map(|info| info.id) != Some(symbol) {
        return Err(HeuristicRenameError::UnknownSymbol);
    }
    validate_identifiers(block, model)?;

    let candidates = collect(block, model, options);
    let exact_symbols = exact_candidate_symbols(&candidates);
    let Some(candidate) = candidates
        .iter()
        .find(|candidate| candidate.symbol == symbol)
    else {
        return Ok(None);
    };
    let Some(preferred) =
        candidate_preferred_name(candidate, &HashMap::new(), &exact_symbols, model, options)
    else {
        return Ok(None);
    };
    if preferred == candidate.old_name {
        return Ok(None);
    }

    let mut cache = RenamePlanCache::new(block, model);
    Ok(resolve_candidate_name(
        &mut cache,
        model,
        options,
        candidate,
        &preferred,
        &HashMap::new(),
    ))
}

/// Renames one symbol when a heuristic covers it.
pub fn rename_symbol_by_heuristics(
    block: &mut Block,
    model: &SemanticModel,
    symbol: SymbolId,
) -> Result<Option<String>, HeuristicRenameError> {
    rename_symbol_by_heuristics_with_options(
        block,
        model,
        symbol,
        &HeuristicRenameOptions::default(),
    )
}

/// Like [`rename_symbol_by_heuristics`], with explicit options.
pub fn rename_symbol_by_heuristics_with_options(
    block: &mut Block,
    model: &SemanticModel,
    symbol: SymbolId,
    options: &HeuristicRenameOptions,
) -> Result<Option<String>, HeuristicRenameError> {
    let name = preview_symbol_by_heuristics_with_options(block, model, symbol, options)?;
    let Some(name) = name else {
        return Ok(None);
    };
    let mut plan = HashMap::new();
    plan.insert(symbol, name.clone());
    apply_renames(block, model, &plan)?;
    Ok(Some(name))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn origin(candidate: &Candidate) -> CandidateOrigin {
        match &candidate.kind {
            CandidateKind::Name { origin, .. } => *origin,
            CandidateKind::Property { exact: true, .. } => CandidateOrigin::Exact,
            CandidateKind::Property { exact: false, .. } => CandidateOrigin::OpenString,
        }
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
        let candidates = collect(&block, &model, &HeuristicRenameOptions::default());
        let origins: Vec<_> = candidates.iter().map(origin).collect();
        assert!(origins.contains(&CandidateOrigin::Exact), "{candidates:?}");
        assert!(
            origins.contains(&CandidateOrigin::OpenString),
            "{candidates:?}"
        );
        assert!(
            candidates
                .iter()
                .all(|candidate| candidate.old_name != "constant"
                    && candidate.old_name != "constructor"),
            "constants and constructors must not produce candidates: {candidates:?}"
        );
    }
}
