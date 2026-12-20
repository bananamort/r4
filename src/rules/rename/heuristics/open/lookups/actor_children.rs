//! Child lookups (`FindFirstChild`, `WaitForChild`) on `Player` actor instances
//! (`localPlayer:WaitForChild('Values')` -> `playerValues`, while collapsing
//! overlapping `PlayerGui` -> `playerGui`).

use crate::nodes::Expression;

use super::super::super::support::{first_string_argument, method_call_parts, unwrap_expression};
use super::super::super::{
    CandidateMatch, CandidateOrigin, MatchContext, QualifiedMatch, Qualifier,
};
use super::super::is_rejected_open_name;

const ACTOR_CHILD_METHODS: &[&str] = &["FindFirstChild", "WaitForChild"];

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    if !ACTOR_CHILD_METHODS.contains(&method.get_name().as_str()) {
        return None;
    }
    let receiver = context.tracker.infer_prefix(prefix)?;
    if !receiver.is_class("Player") {
        return None;
    }
    let name = first_string_argument(call)?;
    if is_rejected_open_name(&name) {
        return None;
    }
    Some(CandidateMatch::Qualified(QualifiedMatch {
        qualifier: Qualifier::ExactText("player"),
        base: name,
        origin: CandidateOrigin::OpenString,
        bare_qualifiers: &[],
        rejected_qualifiers: &[],
    }))
}
