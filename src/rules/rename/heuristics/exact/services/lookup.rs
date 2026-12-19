//! Explicit DataModel service lookups (`GetService`, `FindService`,
//! `game.<Service>`, `game['Run Service']`).

use crate::nodes::Expression;

use super::super::super::support::{
    member_access, method_call_parts, single_string_argument, unwrap_expression,
};
use super::super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};
use super::super::catalog::{canonical_service_name, is_roblox_service};

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let expression = unwrap_expression(expression);
    if let Expression::Call(call) = expression {
        let (method, prefix) = method_call_parts(call)?;
        if !matches!(method.get_name().as_str(), "GetService" | "FindService") {
            return None;
        }
        let receiver = context.tracker.infer_prefix(prefix)?;
        if !receiver.is_data_model() {
            return None;
        }
        let service = single_string_argument(call)?;
        return is_roblox_service(&service).then_some(plain(
            service,
            CandidateOrigin::Exact,
            NameKind::Service,
        ));
    }

    let (prefix, key) = member_access(expression)?;
    let receiver = context.tracker.infer_prefix(prefix)?;
    if !receiver.is_data_model() {
        return None;
    }
    let service = canonical_service_name(&key)?;
    Some(plain(
        service,
        CandidateOrigin::Exact,
        NameKind::ImmutableService,
    ))
}
