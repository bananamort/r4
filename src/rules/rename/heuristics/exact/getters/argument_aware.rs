//! Argument-aware service getters (`GetPlayerFromCharacter`, `Raycast`,
//! `GetDataStore`, `GetOrderedDataStore`).
//!
//! When an argument is `A.B`, only known boilerplate suffixes (`.Parent`,
//! `.Character`, `.Position`, `.CFrame`, `.Origin`) are stripped to extract a
//! clean qualifier from `A`; non-boilerplate field chains fail closed to the
//! base getter name.

use crate::nodes::Expression;
use crate::semantic::SymbolId;

use super::super::super::support::{
    constant_string, direct_identifier, first_argument, member_access, method_call_parts,
    unwrap_expression,
};
use super::super::super::{CandidateMatch, CandidateOrigin, MatchContext, QualifiedMatch};
use super::Receiver;

const CHARACTER_BOILERPLATE: &[&str] = &["Parent", "Character"];
const RAYCAST_BOILERPLATE: &[&str] = &["Position", "CFrame", "Origin", "Parent"];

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
                .and_then(|arg| extract_argument_symbol(context, arg, CHARACTER_BOILERPLATE));
            Some(CandidateMatch::Qualified(QualifiedMatch {
                qualifier,
                qualifier_text: None,
                base: "Player".to_owned(),
                origin: CandidateOrigin::Exact,
                fallback_to_base: true,
            }))
        }
        "Raycast" if Receiver::Classes(&["Workspace", "WorldModel"]).matches(&receiver) => {
            let qualifier = first_argument(call)
                .and_then(|arg| extract_argument_symbol(context, arg, RAYCAST_BOILERPLATE));
            Some(CandidateMatch::Qualified(QualifiedMatch {
                qualifier,
                qualifier_text: None,
                base: "RaycastResult".to_owned(),
                origin: CandidateOrigin::Exact,
                fallback_to_base: true,
            }))
        }
        "GetDataStore" if Receiver::Service("DataStoreService").matches(&receiver) => {
            let qualifier_text = first_argument(call).and_then(constant_string);
            Some(CandidateMatch::Qualified(QualifiedMatch {
                qualifier: None,
                qualifier_text,
                base: "DataStore".to_owned(),
                origin: CandidateOrigin::Exact,
                fallback_to_base: true,
            }))
        }
        "GetOrderedDataStore" if Receiver::Service("DataStoreService").matches(&receiver) => {
            let qualifier_text = first_argument(call).and_then(constant_string);
            Some(CandidateMatch::Qualified(QualifiedMatch {
                qualifier: None,
                qualifier_text,
                base: "OrderedDataStore".to_owned(),
                origin: CandidateOrigin::Exact,
                fallback_to_base: true,
            }))
        }
        _ => None,
    }
}

fn extract_argument_symbol(
    context: &MatchContext<'_, '_>,
    argument: &Expression,
    boilerplate: &[&str],
) -> Option<SymbolId> {
    let argument = unwrap_expression(argument);
    if let Expression::Identifier(identifier) = argument {
        return context.model.resolve_identifier(identifier);
    }
    let (prefix, member) = member_access(argument)?;
    if !boilerplate.contains(&member.as_str()) {
        return None;
    }
    let identifier = direct_identifier(prefix)?;
    context.model.resolve_identifier(identifier)
}
