//! Child engine class lookups (`FindFirstChildOfClass`,
//! `FindFirstChildWhichIsA`), qualifying on clean non-generic receivers,
//! emitting bare class names on proven base receivers, and failing closed on
//! unresolved receivers.

use crate::nodes::{Expression, Prefix};

use super::super::super::names;
use super::super::super::support::{
    direct_identifier, first_string_argument, method_call_parts, prefix_member_access,
    unwrap_expression,
};
use super::super::super::tracker::KnownInstance;
use super::super::super::{
    CandidateMatch, CandidateOrigin, MatchContext, QualifiedMatch, Qualifier,
    GENERIC_ENTITY_QUALIFIERS,
};
use super::super::catalog::is_roblox_class;

const CHILD_CLASS_METHODS: &[&str] = &["FindFirstChildOfClass", "FindFirstChildWhichIsA"];

const CLASS_BASE_QUALIFIERS: &[&str] = &[
    "char",
    "character",
    "localplayer",
    "model",
    "parent",
    "part",
    "player",
    "root",
    "script",
    "starterplayer",
    "workspace",
];

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    let receiver = context.tracker.infer_prefix(prefix)?;
    if !receiver.is_any_instance() {
        return None;
    }
    if !CHILD_CLASS_METHODS.contains(&method.get_name().as_str()) {
        return None;
    }
    let class = first_string_argument(call)?;
    if !is_roblox_class(&class) {
        return None;
    }

    let qualifier = extract_receiver_qualifier(context, prefix, &receiver)?;
    Some(CandidateMatch::Qualified(QualifiedMatch {
        qualifier,
        base: class,
        origin: CandidateOrigin::Exact,
        bare_qualifiers: CLASS_BASE_QUALIFIERS,
        rejected_qualifiers: GENERIC_ENTITY_QUALIFIERS,
    }))
}

fn extract_receiver_qualifier(
    context: &MatchContext<'_, '_>,
    prefix: &Prefix,
    receiver: &KnownInstance,
) -> Option<Qualifier> {
    if let Some(identifier) = direct_identifier(prefix) {
        if let Some(canonical) = canonical_base_receiver(receiver) {
            let name = identifier.get_name();
            if CLASS_BASE_QUALIFIERS.contains(&name.to_ascii_lowercase().as_str())
                || !names::clean_receiver(name)
            {
                return Some(Qualifier::ExactText(canonical));
            }
        }
        return Some(match context.model.resolve_identifier(identifier) {
            Some(symbol) => Qualifier::Symbol(symbol),
            None => Qualifier::Text(identifier.get_name().clone()),
        });
    }

    let (inner, member) = prefix_member_access(prefix)?;
    if matches!(member.as_str(), "LocalPlayer" | "localPlayer")
        && context
            .tracker
            .infer_prefix(inner)
            .is_some_and(|instance| instance.is_service("Players"))
    {
        return Some(Qualifier::ExactText("localPlayer"));
    }
    if member == "Workspace"
        && context
            .tracker
            .infer_prefix(inner)
            .is_some_and(|instance| instance.is_data_model())
    {
        return Some(Qualifier::ExactText("workspace"));
    }
    if !matches!(member.as_str(), "Character" | "Parent") {
        return None;
    }

    let identifier = direct_identifier(inner)?;
    if member == "Character"
        && context
            .tracker
            .infer_prefix(inner)
            .is_some_and(|instance| instance.is_class("Player"))
        && !names::clean_receiver(identifier.get_name())
    {
        return Some(Qualifier::ExactText("player"));
    }
    Some(match context.model.resolve_identifier(identifier) {
        Some(symbol) => Qualifier::Symbol(symbol),
        None => Qualifier::Text(identifier.get_name().clone()),
    })
}

fn canonical_base_receiver(instance: &KnownInstance) -> Option<&'static str> {
    if instance.is_class("Workspace") {
        Some("workspace")
    } else if instance.is_service("StarterPlayer") {
        Some("starterPlayer")
    } else if instance.is_class("Player") {
        Some("player")
    } else if matches!(
        instance.class(),
        Some("Script" | "LocalScript" | "ModuleScript")
    ) {
        Some("script")
    } else {
        None
    }
}
