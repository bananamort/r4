//! Explicit DataModel service lookups (`GetService`, `FindService`).

use crate::nodes::Expression;

use super::super::super::support::{method_call_parts, single_string_argument, unwrap_expression};
use super::super::super::{plain, CandidateMatch, MatchContext, NameKind};
use super::super::catalog::is_roblox_service;

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    if !matches!(method.get_name().as_str(), "GetService" | "FindService") {
        return None;
    }
    let receiver = context.tracker.infer_prefix(prefix)?;
    if !receiver.is_data_model() {
        return None;
    }
    let service = single_string_argument(call)?;
    is_roblox_service(&service).then_some(plain(service, NameKind::Service))
}
