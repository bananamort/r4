//! Argument-aware service getters (`GetPlayerFromCharacter`, `Raycast`,
//! `GetDataStore`, `GetOrderedDataStore`).
//!
//! Each rule fails closed (`None`) whenever the argument is unresolved,
//! dynamic, non-boilerplate, or unsanitized rather than falling back to a
//! speculative generic name.

use crate::nodes::Expression;

use super::super::super::support::{
    constant_string, direct_identifier, first_argument, member_access, method_call_parts,
    unwrap_expression,
};
use super::super::super::{
    CandidateMatch, CandidateOrigin, MatchContext, QualifiedMatch, Qualifier,
    GENERIC_ENTITY_QUALIFIERS,
};
use super::Receiver;

const CHARACTER_BOILERPLATE: &[&str] = &["Parent", "Character"];
const CHARACTER_BARE_QUALIFIERS: &[&str] = &["character", "char"];
const RAYCAST_BOILERPLATE: &[&str] = &["Position", "CFrame", "Origin", "Parent"];
const RAYCAST_BARE_QUALIFIERS: &[&str] = &["origin", "ray"];

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    let receiver = context.tracker.infer_prefix(prefix)?;

    match method.get_name().as_str() {
        "GetPlayerFromCharacter" if Receiver::Service("Players").matches(&receiver) => {
            let qualifier = first_argument(call)
                .and_then(|arg| extract_argument_qualifier(context, arg, CHARACTER_BOILERPLATE))?;
            Some(CandidateMatch::Qualified(QualifiedMatch {
                qualifier,
                base: "Player".to_owned(),
                origin: CandidateOrigin::Exact,
                bare_qualifiers: CHARACTER_BARE_QUALIFIERS,
                rejected_qualifiers: GENERIC_ENTITY_QUALIFIERS,
            }))
        }
        "Raycast" if Receiver::Classes(&["Workspace", "WorldModel"]).matches(&receiver) => {
            let qualifier = first_argument(call)
                .and_then(|arg| extract_argument_qualifier(context, arg, RAYCAST_BOILERPLATE))?;
            Some(CandidateMatch::Qualified(QualifiedMatch {
                qualifier,
                base: "RaycastResult".to_owned(),
                origin: CandidateOrigin::Exact,
                bare_qualifiers: RAYCAST_BARE_QUALIFIERS,
                rejected_qualifiers: GENERIC_ENTITY_QUALIFIERS,
            }))
        }
        "GetDataStore" if Receiver::Service("DataStoreService").matches(&receiver) => {
            let key = first_argument(call).and_then(constant_string)?;
            Some(CandidateMatch::Qualified(QualifiedMatch {
                qualifier: Qualifier::Text(key),
                base: "DataStore".to_owned(),
                origin: CandidateOrigin::Exact,
                bare_qualifiers: &[],
                rejected_qualifiers: &[],
            }))
        }
        "GetOrderedDataStore" if Receiver::Service("DataStoreService").matches(&receiver) => {
            let key = first_argument(call).and_then(constant_string)?;
            Some(CandidateMatch::Qualified(QualifiedMatch {
                qualifier: Qualifier::Text(key),
                base: "OrderedDataStore".to_owned(),
                origin: CandidateOrigin::Exact,
                bare_qualifiers: &[],
                rejected_qualifiers: &[],
            }))
        }
        _ => None,
    }
}

fn extract_argument_qualifier(
    context: &MatchContext<'_, '_>,
    argument: &Expression,
    boilerplate: &[&str],
) -> Option<Qualifier> {
    let argument = unwrap_expression(argument);
    if let Expression::Identifier(identifier) = argument {
        return Some(match context.model.resolve_identifier(identifier) {
            Some(symbol) => Qualifier::Symbol(symbol),
            None => Qualifier::Text(identifier.get_name().clone()),
        });
    }
    let (prefix, member) = member_access(argument)?;
    if !boilerplate.contains(&member.as_str()) {
        return None;
    }
    let identifier = direct_identifier(prefix)?;
    Some(match context.model.resolve_identifier(identifier) {
        Some(symbol) => Qualifier::Symbol(symbol),
        None => Qualifier::Text(identifier.get_name().clone()),
    })
}
