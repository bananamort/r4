//! Container and ancestor lookups (`FindFirstChild`, `WaitForChild`,
//! `FindFirstAncestor`) on non-actor tracked instances.

use crate::nodes::Expression;

use super::super::super::support::{first_string_argument, method_call_parts, unwrap_expression};
use super::super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};

const CHILD_METHODS: &[&str] = &["FindFirstChild", "WaitForChild", "FindFirstAncestor"];

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    if !CHILD_METHODS.contains(&method.get_name().as_str()) {
        return None;
    }
    let receiver = context.tracker.infer_prefix(prefix)?;
    if !receiver.is_any_instance() {
        return None;
    }
    let name = first_string_argument(call)?;
    Some(plain(name, CandidateOrigin::OpenString, NameKind::Default))
}
