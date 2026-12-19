//! `ContextActionService:BindAction(...)` handler parameter matching.

use crate::nodes::FunctionCall;

use super::super::super::support::method_call_parts;
use super::super::super::MatchContext;
use super::{build, find_spec, first_function_argument, CallbackMatch, EventKind};

pub(super) fn match_call(
    context: &MatchContext<'_, '_>,
    call: &FunctionCall,
) -> Vec<CallbackMatch> {
    let Some((method, prefix)) = method_call_parts(call) else {
        return Vec::new();
    };
    if method.get_name() != "BindAction" {
        return Vec::new();
    }
    let Some(function) = first_function_argument(call) else {
        return Vec::new();
    };
    let spec = find_spec(
        context,
        EventKind::Signal,
        "BindAction",
        function.parameters_count(),
        Some(prefix),
    );
    spec.map_or_else(Vec::new, |spec| build(context, spec, function))
}
