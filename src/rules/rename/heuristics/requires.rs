//! Rule 5: `require(...)` stems resolved through `crate::modules`.

use crate::modules::require_naming_path_with_aliases;
use crate::nodes::Expression;

use super::support::unwrap_expression;
use super::MatchContext;

const STEPS_OVER: &[&str] = &["init", "index", "main", "module", "mod"];

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<String> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let path = require_naming_path_with_aliases(call, context.model, context.require_aliases)?;
    let stem = stem_of(&path)?;
    context.module_name(stem)
}

/// Returns the meaningful leaf of a naming path.
///
/// `init`/`index`/`main`/`module`/`mod` step back to the containing folder.
/// Structural leaves (`Parent`, `script`, `.`, `..`), numeric identifiers and
/// external package scopes are rejected.
pub(crate) fn stem_of(path: &[String]) -> Option<&str> {
    if path
        .first()
        .is_some_and(|first| first.starts_with('@') && first.as_str() != "@self")
    {
        return None;
    }

    let mut index = path.len().checked_sub(1)?;
    let mut leaf = path[index].as_str();
    while STEPS_OVER.contains(&leaf) {
        index = index.checked_sub(1)?;
        leaf = path[index].as_str();
    }

    if matches!(leaf, "Parent" | "script" | "." | "..")
        || leaf.starts_with('@')
        || leaf.chars().all(|character| character.is_ascii_digit())
    {
        return None;
    }
    Some(leaf)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn stems_step_over_module_entry_points() {
        let path = |segments: &[&str]| segments.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            stem_of(&path(&[".", "utils", "math_helpers"])),
            Some("math_helpers")
        );
        assert_eq!(stem_of(&path(&[".", "utils", "init"])), Some("utils"));
        assert_eq!(
            stem_of(&path(&["@self", "Modules", "Registry"])),
            Some("Registry")
        );
        assert_eq!(
            stem_of(&path(&["script", "Parent", "InventoryManager"])),
            Some("InventoryManager")
        );
        assert_eq!(stem_of(&path(&[".", "init"])), None);
        assert_eq!(stem_of(&path(&["script", "Parent"])), None);
        assert_eq!(stem_of(&path(&["@jsdotlua", "react"])), None);
        assert_eq!(stem_of(&path(&["script", "123"])), None);
    }
}
