//! Rule 1: `GetService` / `FindService` on a proven `DataModel`.

use crate::nodes::Expression;

use super::support::{
    direct_identifier, method_call_parts, single_string_argument, unwrap_expression,
};
use super::{MatchContext, NameKind};

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<String> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    if !matches!(method.get_name().as_str(), "GetService" | "FindService") {
        return None;
    }
    let identifier = direct_identifier(prefix)?;
    let receiver = context.tracker.infer_identifier(identifier)?;
    if !receiver.is_data_model() {
        return None;
    }

    let service = single_string_argument(call)?;
    context.name(&service, NameKind::Service)
}
