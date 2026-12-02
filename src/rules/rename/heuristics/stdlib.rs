//! Rule 7: uncalled standard-library aliases, before compound properties.

use crate::nodes::Expression;

use super::support::{direct_identifier, unwrap_expression};
use super::{MatchContext, NameKind};

const STDLIB_TABLES: &[&str] = &[
    "math",
    "table",
    "string",
    "task",
    "bit",
    "bit32",
    "utf8",
    "coroutine",
    "os",
    "debug",
    "buffer",
    "vector",
    "io",
    "package",
    "jit",
    "ffi",
];

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<String> {
    let Expression::Field(field) = unwrap_expression(expression) else {
        return None;
    };
    let identifier = direct_identifier(field.get_prefix())?;
    let root = STDLIB_TABLES.iter().copied().find(|table| {
        context
            .model
            .identifier_resolves_to_global(identifier, table)
    })?;
    if !context.model.global_table_is_stable(root) {
        return None;
    }
    context.name(field.get_field().get_name(), NameKind::Default)
}
