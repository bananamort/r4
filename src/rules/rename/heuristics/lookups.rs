//! Rules 2-4: child, class and attribute lookups on tracked Instances.

use crate::nodes::Expression;

use super::support::{first_string_argument, method_call_parts, unwrap_expression};
use super::{MatchContext, NameKind};

const CHILD_METHODS: &[&str] = &["FindFirstChild", "WaitForChild", "FindFirstAncestor"];
const CLASS_METHODS: &[&str] = &[
    "FindFirstChildOfClass",
    "FindFirstChildWhichIsA",
    "FindFirstAncestorOfClass",
    "FindFirstAncestorWhichIsA",
];

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<String> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    let receiver = context.tracker.infer_prefix(prefix)?;
    if !receiver.is_any_instance() {
        return None;
    }

    let method = method.get_name().as_str();
    if CHILD_METHODS.contains(&method)
        || CLASS_METHODS.contains(&method)
        || method == "GetAttribute"
    {
        let name = first_string_argument(call)?;
        return context.name(&name, NameKind::Default);
    }
    None
}
