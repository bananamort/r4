//! Shared expression helpers for heuristic matching.

use crate::nodes::{
    Arguments, BinaryOperator, Expression, FunctionCall, Identifier, Prefix, StringExpression,
    Variable,
};

/// Strips parentheses and `:: Type` casts while preserving the expression.
pub(crate) fn unwrap_expression(mut expression: &Expression) -> &Expression {
    loop {
        match expression {
            Expression::Parenthese(parenthese) => {
                expression = parenthese.inner_expression();
            }
            Expression::TypeCast(cast) => {
                expression = cast.get_expression();
            }
            _ => return expression,
        }
    }
}

/// Returns the direct identifier of a prefix, rejecting chains and calls.
pub(crate) fn direct_identifier(prefix: &Prefix) -> Option<&Identifier> {
    match prefix {
        Prefix::Identifier(identifier) => Some(identifier),
        _ => None,
    }
}

/// Splits a method call into its method name and receiver prefix.
pub(crate) fn method_call_parts(call: &FunctionCall) -> Option<(&Identifier, &Prefix)> {
    Some((call.get_method()?, call.get_prefix()))
}

/// Returns the first call argument expression for tuple calls.
pub(crate) fn first_argument(call: &FunctionCall) -> Option<&Expression> {
    match call.get_arguments() {
        Arguments::Tuple(tuple) => tuple.iter_values().next(),
        Arguments::String(_) | Arguments::Table(_) => None,
    }
}

/// Extracts `(prefix, member_name)` from either dot notation (`a.b`) or
/// constant-string bracket indexing (`a['b']`).
pub(crate) fn member_access(expression: &Expression) -> Option<(&Prefix, String)> {
    match unwrap_expression(expression) {
        Expression::Field(field) => {
            Some((field.get_prefix(), field.get_field().get_name().clone()))
        }
        Expression::Index(index) => Some((index.get_prefix(), constant_string(index.get_index())?)),
        _ => None,
    }
}

/// Extracts `(prefix, member_name)` from a prefix field or constant-string
/// bracket index.
pub(crate) fn prefix_member_access(prefix: &Prefix) -> Option<(&Prefix, String)> {
    match prefix {
        Prefix::Field(field) => Some((field.get_prefix(), field.get_field().get_name().clone())),
        Prefix::Index(index) => Some((index.get_prefix(), constant_string(index.get_index())?)),
        _ => None,
    }
}

/// Extracts `(prefix, member_name)` from a variable field or constant-string
/// bracket index.
pub(crate) fn variable_member_access(variable: &Variable) -> Option<(&Prefix, String)> {
    match variable {
        Variable::Field(field) => Some((field.get_prefix(), field.get_field().get_name().clone())),
        Variable::Index(index) => Some((index.get_prefix(), constant_string(index.get_index())?)),
        Variable::Identifier(_) => None,
    }
}

/// Returns the UTF-8 value of a string expression, failing on invalid bytes.
pub(crate) fn string_value(string: &StringExpression) -> Option<String> {
    std::str::from_utf8(string.get_value())
        .ok()
        .map(str::to_owned)
}

/// Folds a string literal and `..` concatenations into one string.
pub(crate) fn constant_string(expression: &Expression) -> Option<String> {
    match unwrap_expression(expression) {
        Expression::String(string) => string_value(string),
        Expression::Binary(binary) if binary.operator() == BinaryOperator::Concat => {
            let left = constant_string(binary.left())?;
            let right = constant_string(binary.right())?;
            Some(left + &right)
        }
        _ => None,
    }
}

/// Returns the first argument when it is a string literal.
pub(crate) fn first_string_argument(call: &FunctionCall) -> Option<String> {
    match call.get_arguments() {
        Arguments::String(string) => string_value(string),
        Arguments::Tuple(tuple) => tuple.iter_values().next().and_then(constant_string),
        Arguments::Table(_) => None,
    }
}

/// Returns the only argument when it is a string literal.
pub(crate) fn single_string_argument(call: &FunctionCall) -> Option<String> {
    match call.get_arguments() {
        Arguments::String(string) => string_value(string),
        Arguments::Tuple(tuple) => {
            let mut values = tuple.iter_values();
            match (values.next(), values.next()) {
                (Some(expression), None) => constant_string(expression),
                _ => None,
            }
        }
        Arguments::Table(_) => None,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::parse;

    #[test]
    fn constant_folding_handles_concat_and_casts() {
        let block = parse("local a = \"Left\" .. \" Arm\"\nlocal b = (\"AK\" .. \"-47\")");
        let mut expressions = Vec::new();
        for statement in block.iter_statements() {
            if let crate::nodes::Statement::LocalAssign(assignment) = statement {
                expressions.extend(assignment.iter_values());
            }
        }
        assert_eq!(constant_string(expressions[0]).as_deref(), Some("Left Arm"));
        assert_eq!(constant_string(expressions[1]).as_deref(), Some("AK-47"));
    }

    #[test]
    fn member_access_helpers_cover_dot_and_bracket_syntax() {
        let block = parse(
            "local a = game['Run Service']\nlocal b = game.Players\nlocal c = t[key]\ngame['Run Service'] = 1",
        );
        let mut exprs = Vec::new();
        let mut assign_var = None;
        for statement in block.iter_statements() {
            match statement {
                crate::nodes::Statement::LocalAssign(assign) => exprs.extend(assign.iter_values()),
                crate::nodes::Statement::Assign(assign) => {
                    assign_var = assign.iter_variables().next();
                }
                _ => {}
            }
        }
        assert_eq!(
            member_access(exprs[0]).map(|(_, key)| key),
            Some("Run Service".to_owned())
        );
        assert_eq!(
            member_access(exprs[1]).map(|(_, key)| key),
            Some("Players".to_owned())
        );
        assert_eq!(member_access(exprs[2]), None);
        assert_eq!(
            variable_member_access(assign_var.expect("assign var")).map(|(_, key)| key),
            Some("Run Service".to_owned())
        );
    }
}
