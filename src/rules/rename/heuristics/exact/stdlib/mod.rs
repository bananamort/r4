//! Rule 7: uncalled standard-library aliases, validated per dialect and
//! organized by cohesive library family.
//!
//! Each family owns its dialect-specific member catalog and a single uniform
//! [`NamingPolicy`] across all of its members so distinct families (`math.*`
//! vs `os.*` / `table.*`) are never forced through one blanket rule without
//! splitting individual functions inside a family.

mod bit;
mod coroutine;
mod debug;
pub(crate) mod globals;
mod io;
mod math;
mod os;
mod runtime;
mod string;
mod table;
mod task;

use crate::nodes::Expression;
use crate::parser::Dialect;

use super::super::support::{direct_identifier, member_access, unwrap_expression};
use super::super::{plain, CandidateMatch, MatchContext, NameKind};
use super::immutable_global_root;

pub(super) const ALL_DIALECTS: [Dialect; 6] = [
    Dialect::Lua51,
    Dialect::Lua52,
    Dialect::Lua53,
    Dialect::Lua54,
    Dialect::LuaJit,
    Dialect::Luau,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MemberKind {
    Function,
    Handle,
    Scalar,
    Constructor,
    Table,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NamingPolicy {
    Bare,
    Prefixed,
}

pub(crate) fn is_stdlib_table_name(name: &str, dialect: Dialect) -> bool {
    if dialect == Dialect::Default {
        globals::STDLIB_TABLES.contains(&name)
    } else {
        globals::concrete_table_in(name, dialect)
    }
}

fn is_reserved_luau_global_name(name: &str) -> bool {
    matches!(
        name,
        "UserSettings"
            | "delay"
            | "elapsedTime"
            | "printidentity"
            | "spawn"
            | "stats"
            | "tick"
            | "time"
            | "version"
            | "wait"
            | "ypcall"
    )
}

pub(crate) fn is_reserved_global_name(name: &str, dialect: Dialect) -> bool {
    if dialect == Dialect::Default {
        return is_stdlib_table_name(name, dialect)
            || (globals::lua_global_candidate(name)
                && ALL_DIALECTS
                    .iter()
                    .any(|concrete| globals::concrete_lua_global_in(name, *concrete)))
            || is_reserved_luau_global_name(name);
    }
    is_stdlib_table_name(name, dialect)
        || globals::lua_global_in(name, dialect)
        || (dialect == Dialect::Luau && (name == "load" || is_reserved_luau_global_name(name)))
}

pub(super) fn contains(sorted: &[&str], value: &str) -> bool {
    sorted.binary_search(&value).is_ok()
}

fn family_policy(table: &str) -> Option<NamingPolicy> {
    match table {
        "math" => Some(math::POLICY),
        "bit32" | "bit" => Some(bit::POLICY),
        "debug" => Some(debug::POLICY),
        "os" => Some(os::POLICY),
        "table" => Some(table::POLICY),
        "string" => Some(string::POLICY),
        "coroutine" => Some(coroutine::POLICY),
        "io" => Some(io::POLICY),
        "task" => Some(task::POLICY),
        "utf8" | "buffer" | "vector" | "package" | "jit" | "ffi" => Some(runtime::POLICY),
        _ => None,
    }
}

fn concrete_member_in(table: &str, member: &str, dialect: Dialect) -> bool {
    match table {
        "math" => math::member_in(member, dialect),
        "bit32" | "bit" => bit::member_in(table, member, dialect),
        "debug" => debug::member_in(member, dialect),
        "os" => os::member_in(member, dialect),
        "table" => table::member_in(member, dialect),
        "string" => string::member_in(member, dialect),
        "coroutine" => coroutine::member_in(member, dialect),
        "io" => io::member_in(member, dialect),
        "task" => task::member_in(member, dialect),
        "utf8" | "buffer" | "vector" | "package" | "jit" | "ffi" => {
            runtime::member_in(table, member, dialect)
        }
        _ => false,
    }
}

fn member_in(table: &str, member: &str, dialect: Dialect) -> bool {
    if dialect == Dialect::Default {
        return ALL_DIALECTS
            .iter()
            .all(|dialect| concrete_member_in(table, member, *dialect));
    }
    concrete_member_in(table, member, dialect)
}

fn member_kind(table: &str, member: &str, dialect: Dialect) -> Option<MemberKind> {
    if !member_in(table, member, dialect) {
        return None;
    }
    let kind = match table {
        "math" => math::kind(member),
        "table" => table::kind(member),
        "coroutine" => coroutine::kind(member),
        "io" => io::kind(member),
        "utf8" | "buffer" | "vector" | "package" | "jit" | "ffi" => runtime::kind(table, member),
        _ => MemberKind::Function,
    };
    Some(kind)
}

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let expression = unwrap_expression(expression);
    if let Expression::Identifier(identifier) = expression {
        return globals::match_identifier(context, identifier);
    }

    let (prefix, member) = member_access(expression)?;
    let identifier = direct_identifier(prefix)?;
    let table = immutable_global_root(context.model, identifier)?;
    if !globals::STDLIB_TABLES.contains(&table) || !context.model.global_table_is_stable(table) {
        return None;
    }
    let dialect = context.model.dialect();
    let policy = family_policy(table)?;
    match member_kind(table, &member, dialect)? {
        MemberKind::Function | MemberKind::Handle => {
            let candidate = match policy {
                NamingPolicy::Bare if !is_reserved_global_name(&member, dialect) => member,
                NamingPolicy::Bare | NamingPolicy::Prefixed => format!("{table}_{member}"),
            };
            Some(plain(candidate, NameKind::Default))
        }
        MemberKind::Scalar | MemberKind::Constructor | MemberKind::Table => None,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::rename::globals::DEFAULT;
    use crate::rules::rename::heuristics::NameSuggestion;
    use crate::Parser;

    fn suggestions(code: &str, dialect: Dialect) -> Vec<NameSuggestion> {
        let (block, model) = Parser::default()
            .dialect(dialect)
            .parse_analyzed(code)
            .unwrap_or_else(|error| panic!("`{code}` must analyze as {dialect:?}: {error}"));
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .unwrap_or_else(|error| panic!("`{code}` must suggest as {dialect:?}: {error}"))
    }

    fn suggested_a(code: &str, dialect: Dialect) -> Option<String> {
        suggestions(code, dialect)
            .into_iter()
            .find(|suggestion| suggestion.current_name == "a")
            .map(|suggestion| suggestion.suggested_name)
    }

    #[test]
    fn stdlib_families_follow_per_family_naming_and_bracket_syntax() {
        for (code, dialect, expected) in [
            ("local a = math.floor", Dialect::Luau, Some("floor")),
            ("local a = math['floor']", Dialect::Luau, Some("floor")),
            ("local a = bit32.band", Dialect::Luau, Some("band")),
            ("local a = bit.band", Dialect::LuaJit, Some("band")),
            (
                "local a = debug.profilebegin",
                Dialect::Luau,
                Some("debugProfilebegin"),
            ),
            (
                "local a = debug.getmetatable",
                Dialect::Lua54,
                Some("debugGetmetatable"),
            ),
            (
                "local a = buffer.tostring",
                Dialect::Luau,
                Some("bufferTostring"),
            ),
            ("local a = utf8.len", Dialect::Luau, Some("utf8Len")),
            ("local a = os.time", Dialect::Luau, Some("osTime")),
            ("local a = os.date", Dialect::Luau, Some("osDate")),
            ("local a = os.clock", Dialect::Luau, Some("osClock")),
            ("local a = os.remove", Dialect::Lua54, Some("osRemove")),
            ("local a = os['time']", Dialect::Luau, Some("osTime")),
            ("local a = table.insert", Dialect::Luau, Some("tableInsert")),
            (
                "local a = table['remove']",
                Dialect::Luau,
                Some("tableRemove"),
            ),
            (
                "local a = string.format",
                Dialect::Luau,
                Some("stringFormat"),
            ),
            (
                "local a = coroutine.wrap",
                Dialect::Luau,
                Some("coroutineWrap"),
            ),
            ("local a = io.stdout", Dialect::LuaJit, Some("ioStdout")),
            ("local a = task.wait", Dialect::Luau, Some("taskWait")),
            ("local a = vector.zero", Dialect::Luau, None),
            ("local a = vector.one", Dialect::Luau, None),
            ("local a = package.loaded", Dialect::Lua54, None),
        ] {
            assert_eq!(
                suggested_a(code, dialect).as_deref(),
                expected,
                "`{code}` as {dialect:?}"
            );
        }
    }

    #[test]
    fn scalar_constants_constructors_and_tables_are_not_aliases() {
        for (table, member, dialect) in [
            ("math", "huge", Dialect::Lua54),
            ("math", "pi", Dialect::Luau),
            ("math", "maxinteger", Dialect::Lua53),
            ("table", "clone", Dialect::Luau),
            ("table", "create", Dialect::Luau),
            ("buffer", "create", Dialect::Luau),
            ("buffer", "fromstring", Dialect::Luau),
            ("ffi", "new", Dialect::LuaJit),
            ("ffi", "load", Dialect::LuaJit),
            ("io", "open", Dialect::Lua54),
            ("package", "loaded", Dialect::Lua54),
            ("jit", "version", Dialect::LuaJit),
            ("utf8", "charpattern", Dialect::Lua54),
        ] {
            let expected = if member == "loaded" {
                MemberKind::Table
            } else if (table == "math" && matches!(member, "huge" | "pi" | "maxinteger"))
                || (table == "jit" && member == "version")
                || (table == "utf8" && member == "charpattern")
            {
                MemberKind::Scalar
            } else {
                MemberKind::Constructor
            };
            assert_eq!(
                member_kind(table, member, dialect),
                Some(expected),
                "{table}.{member}"
            );
        }
        assert_eq!(member_kind("math", "health", Dialect::Lua54), None);
        assert_eq!(member_kind("table", "health", Dialect::Luau), None);
        assert_eq!(family_policy("unknown"), None);
    }

    #[test]
    fn catalogs_are_per_dialect_and_closed() {
        assert_eq!(
            member_kind("math", "floor", Dialect::Lua51),
            Some(MemberKind::Function)
        );
        assert_eq!(
            member_kind("math", "floor", Dialect::Default),
            Some(MemberKind::Function)
        );
        assert_eq!(
            member_kind("math", "clamp", Dialect::Luau),
            Some(MemberKind::Function)
        );
        assert_eq!(member_kind("math", "clamp", Dialect::Lua54), None);
        assert_eq!(
            member_kind("table", "pack", Dialect::Lua53),
            Some(MemberKind::Function)
        );
        assert_eq!(member_kind("table", "pack", Dialect::Lua51), None);
        assert_eq!(member_kind("table", "pack", Dialect::Default), None);
        assert_eq!(
            member_kind("string", "split", Dialect::Luau),
            Some(MemberKind::Function)
        );
        assert_eq!(member_kind("string", "split", Dialect::Lua54), None);
        assert_eq!(
            member_kind("bit", "band", Dialect::LuaJit),
            Some(MemberKind::Function)
        );
        assert_eq!(member_kind("bit", "band", Dialect::Luau), None);
        assert_eq!(
            member_kind("bit32", "band", Dialect::Luau),
            Some(MemberKind::Function)
        );
        assert_eq!(member_kind("bit32", "band", Dialect::Lua54), None);
        assert_eq!(
            member_kind("bit32", "countlz", Dialect::Luau),
            Some(MemberKind::Function)
        );
        assert_eq!(member_kind("bit32", "countlz", Dialect::Lua53), None);
        assert_eq!(
            member_kind("table", "foreach", Dialect::Luau),
            Some(MemberKind::Function)
        );
        assert_eq!(member_kind("table", "foreach", Dialect::Lua54), None);
        assert_eq!(
            member_kind("buffer", "readstring", Dialect::Luau),
            Some(MemberKind::Function)
        );
        assert_eq!(
            member_kind("utf8", "graphemes", Dialect::Luau),
            Some(MemberKind::Function)
        );
        assert_eq!(
            member_kind("io", "stdout", Dialect::Lua54),
            Some(MemberKind::Handle)
        );
        assert_eq!(member_kind("io", "seek", Dialect::Lua54), None);
        assert_eq!(member_kind("io", "seek", Dialect::LuaJit), None);
        for removed in [
            "atan2", "cosh", "frexp", "ldexp", "log10", "pow", "sinh", "tanh",
        ] {
            assert_eq!(
                member_kind("math", removed, Dialect::Lua51),
                Some(MemberKind::Function),
                "Lua 5.1 keeps `math.{removed}`"
            );
            assert_eq!(
                member_kind("math", removed, Dialect::Luau),
                Some(MemberKind::Function),
                "Luau keeps `math.{removed}`"
            );
            assert_eq!(
                member_kind("math", removed, Dialect::Lua53),
                None,
                "Lua 5.3 removed `math.{removed}`"
            );
            assert_eq!(
                member_kind("math", removed, Dialect::Lua54),
                None,
                "Lua 5.4 removed `math.{removed}`"
            );
            assert_eq!(
                member_kind("math", removed, Dialect::Default),
                None,
                "Default only accepts members common to every dialect"
            );
        }
        assert_eq!(
            member_kind("vector", "zero", Dialect::Luau),
            Some(MemberKind::Scalar)
        );
        assert_eq!(
            member_kind("vector", "one", Dialect::Luau),
            Some(MemberKind::Scalar)
        );
        assert_eq!(
            member_kind("vector", "create", Dialect::Luau),
            Some(MemberKind::Constructor)
        );
    }

    #[test]
    fn every_catalog_member_has_a_classification_and_is_sorted() {
        for (table, members, dialect) in [
            ("math", math::COMMON, Dialect::Lua51),
            ("math", math::LUA_51, Dialect::Lua51),
            ("math", math::LUA_53, Dialect::Lua53),
            ("math", math::LUAU, Dialect::Luau),
            ("string", string::COMMON, Dialect::Lua51),
            ("string", string::LUA_53, Dialect::Lua53),
            ("string", string::LUAU, Dialect::Luau),
            ("table", table::LUA_51, Dialect::Lua51),
            ("table", table::LUA_52, Dialect::Lua52),
            ("table", table::LUA_53, Dialect::Lua53),
            ("table", table::LUAJIT, Dialect::LuaJit),
            ("table", table::LUAU, Dialect::Luau),
            ("os", os::COMMON, Dialect::Lua51),
            ("os", os::LUAU, Dialect::Luau),
            ("io", io::COMMON, Dialect::Lua51),
            ("coroutine", coroutine::LUA_51, Dialect::Lua51),
            ("coroutine", coroutine::LUA_53, Dialect::Lua53),
            ("coroutine", coroutine::LUA_54, Dialect::Lua54),
            ("coroutine", coroutine::LUAU, Dialect::Luau),
            ("debug", debug::LUA_51, Dialect::Lua51),
            ("debug", debug::LUA_52, Dialect::Lua52),
            ("debug", debug::LUA_54, Dialect::Lua54),
            ("debug", debug::LUAU, Dialect::Luau),
            ("package", runtime::PACKAGE_51, Dialect::Lua51),
            ("package", runtime::PACKAGE_52, Dialect::Lua52),
            ("package", runtime::PACKAGE_LUAJIT, Dialect::LuaJit),
            ("utf8", runtime::UTF8_53, Dialect::Lua53),
            ("utf8", runtime::UTF8_LUAU, Dialect::Luau),
            ("bit32", bit::BIT32, Dialect::Lua52),
            ("bit32", bit::BIT32_LUAU, Dialect::Luau),
            ("bit", bit::BIT_LUAJIT, Dialect::LuaJit),
            ("jit", runtime::JIT, Dialect::LuaJit),
            ("ffi", runtime::FFI, Dialect::LuaJit),
            ("buffer", runtime::BUFFER, Dialect::Luau),
            ("vector", runtime::VECTOR, Dialect::Luau),
            ("task", task::ALL, Dialect::Luau),
        ] {
            assert!(members.windows(2).all(|pair| pair[0] < pair[1]));
            for member in members {
                assert!(
                    member_kind(table, member, dialect).is_some(),
                    "{table}.{member} must be classified"
                );
            }
        }
        assert!(globals::LUAU_GLOBALS
            .windows(2)
            .all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn every_table_is_checked_in_every_dialect() {
        for table in globals::STDLIB_TABLES {
            for dialect in ALL_DIALECTS {
                let _ = member_kind(table, "stdout", dialect);
                let _ = member_kind(table, "floor", dialect);
            }
            let _ = member_kind(table, "stdout", Dialect::Default);
        }
        assert_eq!(member_kind("unknown", "member", Dialect::Lua51), None);
        assert!(!concrete_member_in("math", "floor", Dialect::Default));
        assert!(!concrete_member_in("os", "time", Dialect::Default));
        assert!(!concrete_member_in("table", "insert", Dialect::Default));
        assert!(!concrete_member_in("string", "sub", Dialect::Default));
        assert!(!concrete_member_in("coroutine", "wrap", Dialect::Default));
        assert!(!concrete_member_in("debug", "traceback", Dialect::Default));
        assert!(!concrete_member_in("io", "stdout", Dialect::Default));
        assert!(!concrete_member_in("bit32", "band", Dialect::Default));
        assert!(!concrete_member_in("package", "path", Dialect::Default));
        assert!(!concrete_member_in("unknown", "x", Dialect::Lua51));
    }

    #[test]
    fn bare_stdlib_members_avoid_reserved_global_names() {
        for (dialect, expected) in [
            (Dialect::Lua53, Some("mathType")),
            (Dialect::Lua54, Some("mathType")),
            (Dialect::Lua51, None),
            (Dialect::LuaJit, None),
            (Dialect::Luau, None),
            (Dialect::Default, None),
        ] {
            assert_eq!(
                suggested_a("local a = math.type", dialect).as_deref(),
                expected,
                "math.type as {dialect:?}"
            );
        }
        assert!(is_reserved_global_name("type", Dialect::Lua53));
        assert!(is_reserved_global_name("type", Dialect::Lua54));
        assert_eq!(
            suggested_a("local a = math.floor", Dialect::Lua54).as_deref(),
            Some("floor")
        );
    }

    #[test]
    fn bare_globals_are_dialect_scoped() {
        for (code, dialect, expected) in [
            ("local a = pcall", Dialect::Lua54, Some("pcall")),
            ("local a = math", Dialect::Lua54, Some("math")),
            ("local a = rawlen", Dialect::Lua51, None),
            ("local a = rawlen", Dialect::Lua52, Some("rawlen")),
            ("local a = rawlen", Dialect::LuaJit, None),
            ("local a = warn", Dialect::Lua53, None),
            ("local a = warn", Dialect::Lua54, Some("warn")),
            ("local a = unpack", Dialect::Lua51, Some("unpack")),
            ("local a = unpack", Dialect::Lua54, None),
            ("local a = task", Dialect::Lua54, None),
            ("local a = task", Dialect::Luau, Some("task")),
            ("local a = bit", Dialect::LuaJit, Some("bit")),
            ("local a = bit", Dialect::Luau, None),
            ("local a = bit32", Dialect::Lua51, None),
            ("local a = bit32", Dialect::Lua52, Some("bit32")),
            ("local a = utf8", Dialect::Lua52, None),
            ("local a = utf8", Dialect::Lua53, Some("utf8")),
            ("local a = io", Dialect::Lua54, Some("io")),
            ("local a = io", Dialect::Luau, None),
            ("local a = wait", Dialect::Lua54, None),
            ("local a = wait", Dialect::Luau, Some("wait")),
            (
                "local a = UserSettings",
                Dialect::Luau,
                Some("userSettings"),
            ),
            ("local a = typeof", Dialect::Luau, None),
            ("local a = Vector3", Dialect::Luau, None),
            ("local a = math", Dialect::Default, Some("math")),
            ("local a = pcall", Dialect::Default, Some("pcall")),
            ("local a = rawlen", Dialect::Default, None),
            ("local a = warn", Dialect::Default, None),
            ("local a = io", Dialect::Default, None),
            ("local a = task", Dialect::Default, None),
        ] {
            assert_eq!(
                suggested_a(code, dialect).as_deref(),
                expected,
                "`{code}` as {dialect:?}"
            );
        }
    }

    #[test]
    fn bare_globals_follow_immutable_alias_chains() {
        let suggestions = suggestions(
            "local first = pcall\nlocal second = first\nreturn second",
            Dialect::Luau,
        );
        assert_eq!(suggestions.len(), 2, "{suggestions:?}");
        assert_eq!(suggestions[0].current_name, "first");
        assert_eq!(suggestions[0].suggested_name, "pcall");
        assert_eq!(suggestions[1].current_name, "second");
        assert_eq!(suggestions[1].suggested_name, "pcall");
    }

    #[test]
    fn bare_globals_fail_closed_when_unstable() {
        for code in [
            "local pcall = {}\nlocal a = pcall",
            "local math = {}\nlocal a = math",
            "math = {}\nlocal a = math",
            "load('return 1')\nlocal a = math",
            "setfenv(1, {})\nlocal a = math",
            "local a = typeof",
            "local a = Vector3",
        ] {
            let suggestions = suggestions(code, Dialect::Luau);
            assert!(
                suggestions.is_empty(),
                "`{code}` must fail closed: {suggestions:?}"
            );
        }
    }

    #[test]
    fn luau_only_members_are_scoped() {
        for (member, dialect, expected) in [
            ("coroutine.close", Dialect::Luau, Some("coroutineClose")),
            ("coroutine.close", Dialect::Lua53, None),
            ("coroutine.close", Dialect::Lua54, Some("coroutineClose")),
            ("coroutine.close", Dialect::Default, None),
            (
                "debug.getmemorycategory",
                Dialect::Luau,
                Some("debugGetmemorycategory"),
            ),
            ("debug.getmemorycategory", Dialect::Lua54, None),
            ("debug.getmemorycategory", Dialect::Default, None),
        ] {
            let code = format!("local a = {member}");
            assert_eq!(
                suggested_a(&code, dialect).as_deref(),
                expected,
                "`{member}` as {dialect:?}"
            );
        }
    }

    #[test]
    fn bare_global_catalogs_cover_every_dialect_branch() {
        for table in globals::STDLIB_TABLES {
            for dialect in ALL_DIALECTS {
                let _ = globals::table_in(table, dialect);
            }
            let _ = globals::table_in(table, Dialect::Default);
        }
        for name in DEFAULT {
            assert_eq!(
                globals::lua_global_candidate(name),
                !matches!(name, "arg" | "_G" | "_VERSION"),
                "`{name}`"
            );
            let _ = globals::lua_global_in(name, Dialect::Default);
        }
        for name in ["rawlen", "warn"] {
            assert!(globals::lua_global_candidate(name), "`{name}`");
            let _ = globals::lua_global_in(name, Dialect::Default);
        }
        for name in ["Vector3", "not_a_global"] {
            assert!(!globals::lua_global_candidate(name), "`{name}`");
        }
        for dialect in [
            Dialect::Lua51,
            Dialect::Lua52,
            Dialect::Lua53,
            Dialect::Lua54,
        ] {
            for name in ["print", "rawlen", "warn", "unpack"] {
                let _ = globals::concrete_lua_global_in(name, dialect);
            }
        }
        assert!(globals::concrete_lua_global_in("print", Dialect::Luau));
        assert!(!globals::concrete_lua_global_in("print", Dialect::Default));
        assert!(!globals::concrete_table_in("unknown", Dialect::Lua51));
        assert!(!globals::luau_global_in("wait", Dialect::Default));
        assert!(globals::luau_global_in("wait", Dialect::Luau));
        assert!(is_reserved_global_name("print", Dialect::Luau));
        assert!(is_reserved_global_name("load", Dialect::Luau));
        assert!(is_reserved_global_name("wait", Dialect::Luau));
        assert!(is_reserved_global_name("load", Dialect::Lua54));
        assert!(!is_reserved_global_name("wait", Dialect::Lua54));
        assert!(is_reserved_global_name("task", Dialect::Luau));
        assert!(!is_reserved_global_name("task", Dialect::Lua54));
        assert!(!is_reserved_global_name("settings", Dialect::Luau));
        for reserved in [
            "load",
            "unpack",
            "loadstring",
            "setfenv",
            "getfenv",
            "warn",
            "rawlen",
            "dofile",
            "loadfile",
            "module",
            "wait",
            "spawn",
            "delay",
            "tick",
            "task",
            "io",
        ] {
            assert!(
                is_reserved_global_name(reserved, Dialect::Default),
                "`{reserved}` must be reserved under Dialect::Default"
            );
        }
        assert!(!is_reserved_global_name("settings", Dialect::Default));
        for reserved in [
            "time",
            "elapsedTime",
            "version",
            "stats",
            "ypcall",
            "printidentity",
            "UserSettings",
        ] {
            assert!(
                is_reserved_global_name(reserved, Dialect::Luau),
                "`{reserved}` must be reserved under Dialect::Luau"
            );
            assert!(
                is_reserved_global_name(reserved, Dialect::Default),
                "`{reserved}` must be reserved under Dialect::Default"
            );
            assert!(
                !is_reserved_global_name(reserved, Dialect::Lua54),
                "`{reserved}` must not be reserved under Dialect::Lua54"
            );
        }
        assert!(!is_reserved_global_name("settings", Dialect::Lua54));
    }
}
