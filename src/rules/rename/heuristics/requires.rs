//! Rule 5: `require(...)` stems resolved through `crate::modules`.
//!
//! Dotted module paths (`telescope.builtin`, `cjson.safe`) and dotted file stems
//! (`./foo.bar`) are resolved by the naming-path splitter before this rule sees
//! the segments. Single bare third-party package hosts still fail closed.

use crate::modules::require_naming_path_with_aliases;
use crate::nodes::Expression;

use super::catalog::is_roblox_service;
use super::support::unwrap_expression;
use super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};

const STEPS_OVER: &[&str] = &["init", "index", "main", "module", "mod", "lua", "luau"];

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let path = require_naming_path_with_aliases(call, context.model, context.require_aliases)?;
    if !is_local_path(&path) {
        return None;
    }
    let stem = stem_of(&path)?;
    Some(plain(
        stem.to_owned(),
        CandidateOrigin::OpenString,
        NameKind::Module,
    ))
}

/// Rejects bare third-party package hosts.
///
/// Relative paths, `@self` paths, instance roots and multi-segment paths are
/// local enough to infer a module stem. A single bare component such as
/// `require("react")` is an open third-party host, so it fails closed.
fn is_local_path(path: &[String]) -> bool {
    let Some(first) = path.first() else {
        return false;
    };
    if first.starts_with('@') {
        return first == "@self";
    }
    if matches!(
        first.as_str(),
        "." | ".." | "script" | "game" | "workspace" | "Workspace"
    ) || is_roblox_service(first)
    {
        return true;
    }
    path.len() > 1
}

/// Returns the meaningful leaf of a naming path.
///
/// `init`/`index`/`main`/`module`/`mod` step back to the containing folder, as
/// do `.lua`/`.luau` file extensions. Structural leaves (`Parent`, `script`,
/// `.`, `..`), numeric identifiers and external package scopes are rejected.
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

    if matches!(
        leaf,
        "Parent" | "script" | "game" | "workspace" | "Workspace" | "." | ".."
    ) || leaf.starts_with('@')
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
    fn stems_step_over_module_entry_points_and_extensions() {
        let path = |segments: &[&str]| segments.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            stem_of(&path(&[".", "utils", "math_helpers"])),
            Some("math_helpers")
        );
        assert_eq!(stem_of(&path(&[".", "utils", "init"])), Some("utils"));
        assert_eq!(stem_of(&path(&[".", "foo", "lua"])), Some("foo"));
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
        assert_eq!(stem_of(&path(&["game"])), None);
        assert_eq!(stem_of(&path(&["workspace"])), None);
        assert_eq!(stem_of(&path(&["@jsdotlua", "react"])), None);
        assert_eq!(stem_of(&path(&["script", "123"])), None);
    }

    #[test]
    fn bare_package_hosts_are_not_local_paths() {
        let path = |segments: &[&str]| segments.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(is_local_path(&path(&[".", "utils", "math_helpers"])));
        assert!(is_local_path(&path(&["@self", "Modules", "Registry"])));
        assert!(is_local_path(&path(&["script", "Parent", "Inventory"])));
        assert!(is_local_path(&path(&[
            "ReplicatedStorage",
            "Shared",
            "Config"
        ])));
        assert!(is_local_path(&path(&["utils", "math_helpers"])));
        assert!(is_local_path(&path(&["Debris", "Child"])));
        assert!(!is_local_path(&path(&["react"])));
        assert!(!is_local_path(&path(&["ffi"])));
        assert!(!is_local_path(&path(&["@jsdotlua", "react"])));
    }
}
