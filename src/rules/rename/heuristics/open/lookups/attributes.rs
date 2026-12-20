//! Attribute lookups (`:GetAttribute(...)`) on tracked instances.

use crate::nodes::Expression;

use super::super::super::support::{first_string_argument, method_call_parts, unwrap_expression};
use super::super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};
use super::super::is_rejected_open_name;

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    if method.get_name() != "GetAttribute" {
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
    Some(plain(name, CandidateOrigin::OpenString, NameKind::Default))
}
