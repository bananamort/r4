//! Rule 5: `require(...)` stems resolved through `crate::modules`.
//!
//! `crate::modules::require_naming_path` preserves dots inside a component, so
//! this rule distinguishes slash-less dotted Lua modules (`telescope.builtin`)
//! from relative filenames (`./player.server.luau`, `./foo.bar`, `./foo.v2`).
//! Malformed relative segments (`..foo/`) and bare third-party package hosts
//! fail closed.

use crate::modules::require_naming_path_with_aliases;
use crate::nodes::Expression;

use super::super::exact::catalog::is_roblox_service;
use super::super::support::unwrap_expression;
use super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};

/// Script suffixes and extensions stripped from the right of a leaf segment.
const LEAF_SUFFIXES: &[&str] = &[
    "luau", "lua", "server", "client", "spec", "story", "mod", "module", "init", "index", "main",
];

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let path = require_naming_path_with_aliases(call, context.model, context.require_aliases)?;
    let stem = module_stem(&path)?;
    Some(plain(stem, CandidateOrigin::OpenString, NameKind::Module))
}

/// Resolves the meaningful module stem from a naming path.
fn module_stem(path: &[String]) -> Option<String> {
    let first = path.first()?;
    if first.starts_with('@') && first != "@self" {
        return None;
    }
    if path.len() == 1 {
        if first == "." || first == ".." || first.starts_with('.') || first == "@self" {
            return None;
        }
        if first.contains('.') {
            return dotted_module_stem(first);
        }
        return None;
    }
    if has_invalid_dot_prefix_segment(path) || !is_local_path(path) {
        return None;
    }
    local_stem(path)
}

fn has_invalid_dot_prefix_segment(path: &[String]) -> bool {
    path.iter()
        .any(|segment| segment.starts_with('.') && segment != "." && segment != "..")
}

/// A slash-less dotted Lua module keeps only its final module stem.
fn dotted_module_stem(specifier: &str) -> Option<String> {
    if specifier.starts_with('.') || specifier.contains("..") {
        return None;
    }
    let mut parts: Vec<&str> = specifier.split('.').collect();
    if parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    while parts
        .last()
        .is_some_and(|part| matches_ignore_ascii_case(part, &["lua", "luau"]))
    {
        parts.pop();
    }
    valid_stem(parts.last().copied()?)
}

fn matches_ignore_ascii_case(value: &str, candidates: &[&str]) -> bool {
    candidates
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(value))
}

/// Resolves a slashed, relative or instance path, stepping to the parent only
/// when the entire leaf collapses into a script suffix or extension.
fn local_stem(path: &[String]) -> Option<String> {
    let mut index = path.len().checked_sub(1)?;
    loop {
        let segment = &path[index];
        if is_structural_segment(segment) {
            return None;
        }
        let mut parts: Vec<&str> = segment.split('.').collect();
        if parts.iter().any(|part| part.is_empty()) {
            return None;
        }
        while parts
            .last()
            .is_some_and(|part| matches_ignore_ascii_case(part, LEAF_SUFFIXES))
        {
            parts.pop();
        }
        if parts.is_empty() {
            index = index.checked_sub(1)?;
            continue;
        }
        if parts.len() == 1 {
            return valid_stem(parts[0]);
        }
        return valid_stem(&parts.join("_"));
    }
}

fn valid_stem(stem: &str) -> Option<String> {
    if stem.is_empty()
        || is_structural_segment(stem)
        || stem.starts_with('@')
        || stem.chars().all(|character| character.is_ascii_digit())
    {
        return None;
    }
    Some(stem.to_owned())
}

fn is_structural_segment(segment: &str) -> bool {
    matches!(
        segment,
        "Parent" | "script" | "game" | "workspace" | "Workspace" | "." | ".." | "@self"
    )
}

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

#[cfg(test)]
mod test {
    use super::*;

    fn path(segments: &[&str]) -> Vec<String> {
        segments
            .iter()
            .map(|segment| (*segment).to_owned())
            .collect()
    }

    #[test]
    fn module_stems_handle_dotted_files_and_script_suffixes() {
        for (segments, expected) in [
            (&[".", "player.server.luau"][..], "player"),
            (&[".", "hud.client.luau"][..], "hud"),
            (&[".", "utils", "init.luau"][..], "utils"),
            (&[".", "Utils", "Init.luau"][..], "Utils"),
            (&[".", "Utils", "Init.Lua"][..], "Utils"),
            (&[".", "Hud", "Index.LUAU"][..], "Hud"),
            (&[".", "foo.Luau"][..], "foo"),
            (&[".", "foo.LUA"][..], "foo"),
            (&[".", "player.Server.Luau"][..], "player"),
            (&[".", "hud.Client.LUA"][..], "hud"),
            (&[".", "foo.bar"][..], "foo_bar"),
            (&[".", "foo.v2"][..], "foo_v2"),
            (&[".", "foo.bar.luau"][..], "foo_bar"),
            (&[".", "foo.server"][..], "foo"),
            (&[".", "foo.lua"][..], "foo"),
            (&[".", "utils", "init"][..], "utils"),
            (&["telescope.builtin"][..], "builtin"),
            (&["telescope.Builtin.LUAU"][..], "Builtin"),
            (&["cjson.safe"][..], "safe"),
            (&["socket.http"][..], "http"),
            (&[".", "utils", "math_helpers"][..], "math_helpers"),
            (&["@self", "Modules", "Registry"][..], "Registry"),
            (
                &["script", "Parent", "InventoryManager"][..],
                "InventoryManager",
            ),
        ] {
            assert_eq!(
                module_stem(&path(segments)).as_deref(),
                Some(expected),
                "{segments:?}"
            );
        }
    }

    #[test]
    fn bare_packages_malformed_dots_and_structural_leaves_fail_closed() {
        for segments in [
            &["."][..],
            &[".."][..],
            &["..foo"][..],
            &["..foo", "bar"][..],
            &[".foo", "bar"][..],
            &["..", "foo", "..bar"][..],
            &["react"][..],
            &["ffi"][..],
            &["telescope"][..],
            &["@jsdotlua", "react"][..],
            &["@lune", "roblox"][..],
            &["@self"][..],
            &["script", "Parent"][..],
            &["game"][..],
            &["workspace"][..],
            &["script", "123"][..],
            &["a..b"][..],
            &[".", "init"][..],
            &[".", "server"][..],
        ] {
            assert_eq!(module_stem(&path(segments)), None, "{segments:?}");
        }
    }

    #[test]
    fn bare_package_hosts_are_not_local_paths() {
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
