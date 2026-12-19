//! Assignable callback properties (`ProcessReceipt`, `OnServerInvoke`) via
//! field/bracket assignment or dotted function statements.

use crate::nodes::{AssignStatement, FieldExpression, FunctionStatement, Prefix};

use super::super::super::support::variable_member_access;
use super::super::super::MatchContext;
use super::{build, build_parameters, find_spec, function_expression, CallbackMatch, EventKind};

pub(super) fn match_assign(
    context: &MatchContext<'_, '_>,
    assignment: &AssignStatement,
) -> Vec<CallbackMatch> {
    let mut matches = Vec::new();
    for (variable, value) in assignment.iter_variables().zip(assignment.iter_values()) {
        let Some((prefix, event_name)) = variable_member_access(variable) else {
            continue;
        };
        let Some(function) = function_expression(value) else {
            continue;
        };
        let spec = find_spec(
            context,
            EventKind::Callback,
            &event_name,
            function.parameters_count(),
            Some(prefix),
        );
        if let Some(spec) = spec {
            matches.extend(build(context, spec, function));
        }
    }
    matches
}

pub(super) fn match_function(
    context: &MatchContext<'_, '_>,
    function: &FunctionStatement,
) -> Vec<CallbackMatch> {
    let name = function.get_name();
    if name.has_method() {
        return Vec::new();
    }
    let Some((event, parents)) = name.get_field_names().split_last() else {
        return Vec::new();
    };
    let mut base = Prefix::Identifier(name.get_name().clone());
    for field in parents {
        base = Prefix::Field(Box::new(FieldExpression::new(base, field.clone())));
    }
    let spec = find_spec(
        context,
        EventKind::Callback,
        event.get_name(),
        function.parameters_count(),
        Some(&base),
    );
    spec.map_or_else(Vec::new, |spec| {
        let parameters: Vec<_> = function.iter_parameters().collect();
        build_parameters(context, spec, &parameters)
    })
}
