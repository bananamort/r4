//! Ancestor engine class lookups (`FindFirstAncestorOfClass`,
//! `FindFirstAncestorWhichIsA`).

use crate::nodes::Expression;

use super::super::super::support::{first_string_argument, method_call_parts, unwrap_expression};
use super::super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};
use super::super::catalog::is_roblox_class;

const ANCESTOR_CLASS_METHODS: &[&str] = &["FindFirstAncestorOfClass", "FindFirstAncestorWhichIsA"];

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
    if !ANCESTOR_CLASS_METHODS.contains(&method.get_name().as_str()) {
        return None;
    }
    let class = first_string_argument(call)?;
    is_roblox_class(&class).then_some(plain(class, CandidateOrigin::Exact, NameKind::Default))
}
