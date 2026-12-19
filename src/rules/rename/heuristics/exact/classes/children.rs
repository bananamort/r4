//! Child engine class lookups (`FindFirstChildOfClass`,
//! `FindFirstChildWhichIsA`), qualifying on clean non-generic receivers so
//! distinct targets do not collapse onto one name.

use crate::nodes::Expression;

use super::super::super::support::{
    direct_identifier, first_string_argument, method_call_parts, unwrap_expression,
};
use super::super::super::{CandidateMatch, CandidateOrigin, MatchContext, QualifiedMatch};
use super::super::catalog::is_roblox_class;

const CHILD_CLASS_METHODS: &[&str] = &["FindFirstChildOfClass", "FindFirstChildWhichIsA"];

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

    let qualifier = direct_identifier(prefix).and_then(|id| context.model.resolve_identifier(id));
    Some(CandidateMatch::Qualified(QualifiedMatch {
        qualifier,
        qualifier_text: None,
        base: class,
        origin: CandidateOrigin::Exact,
        fallback_to_base: true,
    }))
}
