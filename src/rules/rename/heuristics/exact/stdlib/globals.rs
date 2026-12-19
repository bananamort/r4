//! Bare Lua/Luau standard-library table and global function aliases.

use crate::nodes::{Identifier, BINDING_KEYWORDS};
use crate::parser::Dialect;
use crate::rules::rename::globals::DEFAULT;

use super::super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};
use super::super::immutable_global_root;
use super::ALL_DIALECTS;

pub(crate) const STDLIB_TABLES: &[&str] = &[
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

/// Roblox Luau bare globals that are functions, not constructors.
///
/// `typeof` is included so the Luau catalog is complete; the name is filtered
/// from suggestions because it is reserved by [`BINDING_KEYWORDS`].
pub(super) const LUAU_GLOBALS: &[&str] = &[
    "UserSettings",
    "delay",
    "elapsedTime",
    "printidentity",
    "settings",
    "spawn",
    "stats",
    "tick",
    "time",
    "typeof",
    "version",
    "wait",
    "ypcall",
];

pub(super) fn concrete_table_in(table: &str, dialect: Dialect) -> bool {
    match table {
        "math" | "table" | "string" | "coroutine" | "os" | "debug" => true,
        "task" | "buffer" | "vector" => dialect == Dialect::Luau,
        "bit" | "jit" | "ffi" => dialect == Dialect::LuaJit,
        "bit32" => matches!(dialect, Dialect::Lua52 | Dialect::Lua53 | Dialect::Luau),
        "utf8" => matches!(dialect, Dialect::Lua53 | Dialect::Lua54 | Dialect::Luau),
        "io" | "package" => matches!(
            dialect,
            Dialect::Lua51 | Dialect::Lua52 | Dialect::Lua53 | Dialect::Lua54 | Dialect::LuaJit
        ),
        _ => false,
    }
}

pub(super) fn table_in(table: &str, dialect: Dialect) -> bool {
    if dialect == Dialect::Default {
        ALL_DIALECTS
            .iter()
            .all(|dialect| concrete_table_in(table, *dialect))
    } else {
        concrete_table_in(table, dialect)
    }
}

pub(super) fn lua_global_candidate(name: &str) -> bool {
    (DEFAULT.contains(&name) && !matches!(name, "arg" | "_G" | "_VERSION"))
        || matches!(name, "rawlen" | "warn")
}

pub(super) fn concrete_lua_global_in(name: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Lua51 | Dialect::LuaJit => !matches!(name, "rawlen" | "warn"),
        Dialect::Lua52 | Dialect::Lua53 => !matches!(
            name,
            "gcinfo"
                | "getfenv"
                | "loadstring"
                | "module"
                | "newproxy"
                | "setfenv"
                | "unpack"
                | "warn"
        ),
        Dialect::Lua54 => !matches!(
            name,
            "gcinfo" | "getfenv" | "loadstring" | "module" | "newproxy" | "setfenv" | "unpack"
        ),
        Dialect::Luau => !matches!(
            name,
            "dofile" | "io" | "load" | "loadfile" | "module" | "package"
        ),
        Dialect::Default => false,
    }
}

pub(super) fn lua_global_in(name: &str, dialect: Dialect) -> bool {
    if !lua_global_candidate(name) {
        return false;
    }
    if dialect == Dialect::Default {
        ALL_DIALECTS
            .iter()
            .all(|dialect| concrete_lua_global_in(name, *dialect))
    } else {
        concrete_lua_global_in(name, dialect)
    }
}

pub(super) fn luau_global_in(name: &str, dialect: Dialect) -> bool {
    dialect == Dialect::Luau && LUAU_GLOBALS.contains(&name)
}

fn bare_global_in(name: &str, dialect: Dialect) -> bool {
    table_in(name, dialect) || lua_global_in(name, dialect) || luau_global_in(name, dialect)
}

pub(super) fn match_identifier(
    context: &MatchContext<'_, '_>,
    identifier: &Identifier,
) -> Option<CandidateMatch> {
    let name = immutable_global_root(context.model, identifier)?;
    if BINDING_KEYWORDS.contains(&name)
        || !bare_global_in(name, context.model.dialect())
        || !context.model.global_binding_is_stable(name)
    {
        return None;
    }
    Some(plain(
        name.to_owned(),
        CandidateOrigin::Exact,
        NameKind::StdlibGlobal,
    ))
}
