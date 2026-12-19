//! Single-hop container child lookups (`FindFirstChild`, `WaitForChild`) on
//! non-actor tracked instances.

use crate::nodes::{Expression, Prefix};

use super::super::super::support::{
    direct_identifier, first_string_argument, method_call_parts, unwrap_expression,
};
use super::super::super::{CandidateMatch, ChildLookupMatch, MatchContext};
use super::super::is_rejected_open_name;

const CHILD_METHODS: &[&str] = &["FindFirstChild", "WaitForChild"];
const CHAINED_LOOKUP_METHODS: &[&str] = &[
    "FindFirstAncestor",
    "FindFirstAncestorOfClass",
    "FindFirstAncestorWhichIsA",
    "FindFirstChild",
    "FindFirstChildOfClass",
    "FindFirstChildWhichIsA",
    "WaitForChild",
];

fn is_chained_lookup_prefix(mut prefix: &Prefix) -> bool {
    loop {
        match prefix {
            Prefix::Parenthese(parenthese) => {
                return matches!(
                    unwrap_expression(parenthese.inner_expression()),
                    Expression::Call(call)
                        if call.get_method().is_some_and(|method| {
                            CHAINED_LOOKUP_METHODS.contains(&method.get_name().as_str())
                        })
                );
            }
            Prefix::Call(call) => {
                return call.get_method().is_some_and(|method| {
                    CHAINED_LOOKUP_METHODS.contains(&method.get_name().as_str())
                });
            }
            Prefix::Field(_) | Prefix::Index(_) | Prefix::Identifier(_) => return false,
            Prefix::TypeInstantiation(inst) => prefix = inst.get_prefix(),
        }
    }
}

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    if !CHILD_METHODS.contains(&method.get_name().as_str()) || is_chained_lookup_prefix(prefix) {
        return None;
    }
    let receiver = context.tracker.infer_prefix(prefix)?;
    if !receiver.is_any_instance() {
        return None;
    }
    let name = first_string_argument(call)?;
    if is_rejected_open_name(&name) {
        return None;
    }
    let receiver_symbol =
        direct_identifier(prefix).and_then(|id| context.model.resolve_identifier(id));
    Some(CandidateMatch::ChildLookup(ChildLookupMatch {
        receiver: receiver_symbol,
        name,
    }))
}
