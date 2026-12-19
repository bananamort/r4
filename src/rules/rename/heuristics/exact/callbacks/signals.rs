//! Event signal connections (`:Connect`, legacy `:connect`, and `:Once`).

use crate::nodes::FunctionCall;

use super::super::super::support::{method_call_parts, prefix_member_access};
use super::super::super::MatchContext;
use super::{build, find_spec, first_function_argument, CallbackMatch, EventKind};

pub(super) fn match_call(
    context: &MatchContext<'_, '_>,
    call: &FunctionCall,
) -> Vec<CallbackMatch> {
    let Some((method, prefix)) = method_call_parts(call) else {
        return Vec::new();
    };
    if !matches!(method.get_name().as_str(), "Connect" | "connect" | "Once") {
        return Vec::new();
    }
    let Some((base, event_name)) = prefix_member_access(prefix) else {
        return Vec::new();
    };
    let Some(function) = first_function_argument(call) else {
        return Vec::new();
    };
    let spec = find_spec(
        context,
        EventKind::Signal,
        &event_name,
        function.parameters_count(),
        Some(base),
    );
    spec.map_or_else(Vec::new, |spec| build(context, spec, function))
}
