//! Rule 7: uncalled standard-library function aliases, before compound properties.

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

/// Scalar constants on standard-library tables.
///
/// They are values, not callable function aliases, so renaming `local a =
/// math.huge` to `local huge = math.huge` would hide the constant. Non-scalar
/// constants such as `vector.zero` remain eligible.
const SCALAR_CONSTANTS: &[(&str, &str)] = &[
    ("math", "huge"),
    ("math", "pi"),
    ("math", "maxinteger"),
    ("math", "mininteger"),
    ("math", "nan"),
];

/// Constructor-like members are not plain function aliases.
///
/// Renaming `local x = ffi.new` to `local new = ffi.new` hides that the value
/// is a constructor and invites the same name for unrelated factories. The
/// pass fails closed instead.
const CONSTRUCTOR_MEMBERS: &[&str] = &["new", "create", "clone", "init"];

fn is_scalar_constant(table: &str, field: &str) -> bool {
    SCALAR_CONSTANTS
        .iter()
        .any(|(constant_table, constant)| *constant_table == table && *constant == field)
}

fn is_constructor_member(field: &str) -> bool {
    CONSTRUCTOR_MEMBERS.contains(&field)
}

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
    let field = field.get_field().get_name().as_str();
    if is_scalar_constant(root, field) || is_constructor_member(field) {
        return None;
    }
    context.name(field, NameKind::Default)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn scalar_constants_and_constructors_are_not_aliases() {
        for field in ["huge", "pi", "maxinteger", "mininteger", "nan"] {
            assert!(is_scalar_constant("math", field));
        }
        for field in ["new", "create", "clone", "init"] {
            assert!(is_constructor_member(field));
        }
        assert!(!is_constructor_member("floor"));
    }
}
