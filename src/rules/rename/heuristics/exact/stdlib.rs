//! Rule 7: uncalled standard-library aliases, validated per dialect.

use crate::nodes::{Expression, Identifier, BINDING_KEYWORDS};
use crate::parser::Dialect;
use crate::rules::rename::globals::DEFAULT;

use super::super::support::{direct_identifier, unwrap_expression};
use super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};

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

const ALL_DIALECTS: [Dialect; 6] = [
    Dialect::Lua51,
    Dialect::Lua52,
    Dialect::Lua53,
    Dialect::Lua54,
    Dialect::LuaJit,
    Dialect::Luau,
];

const MATH_COMMON: &[&str] = &[
    "abs",
    "acos",
    "asin",
    "atan",
    "ceil",
    "cos",
    "deg",
    "exp",
    "floor",
    "fmod",
    "huge",
    "log",
    "max",
    "min",
    "modf",
    "pi",
    "rad",
    "random",
    "randomseed",
    "sin",
    "sqrt",
    "tan",
];
/// Lua 5.1/5.2/LuaJIT compatibility functions removed or deprecated in 5.3.
const MATH_51: &[&str] = &[
    "atan2", "cosh", "frexp", "ldexp", "log10", "pow", "sinh", "tanh",
];
const MATH_53: &[&str] = &["maxinteger", "mininteger", "tointeger", "type", "ult"];
const MATH_LUAU: &[&str] = &[
    "abs",
    "acos",
    "asin",
    "atan",
    "atan2",
    "ceil",
    "clamp",
    "cos",
    "cosh",
    "deg",
    "exp",
    "floor",
    "fmod",
    "frexp",
    "huge",
    "isfinite",
    "isinf",
    "isnan",
    "ldexp",
    "lerp",
    "log",
    "log10",
    "map",
    "max",
    "min",
    "modf",
    "noise",
    "pi",
    "pow",
    "rad",
    "random",
    "randomseed",
    "round",
    "sign",
    "sin",
    "sinh",
    "sqrt",
    "tan",
    "tanh",
];

const STRING_COMMON: &[&str] = &[
    "byte", "char", "dump", "find", "format", "gmatch", "gsub", "len", "lower", "match", "rep",
    "reverse", "sub", "upper",
];
const STRING_53: &[&str] = &["pack", "packsize", "unpack"];
const STRING_LUAU: &[&str] = &["pack", "packsize", "split", "unpack"];

const TABLE_51: &[&str] = &[
    "concat", "foreach", "foreachi", "getn", "insert", "maxn", "remove", "sort",
];
const TABLE_52: &[&str] = &["concat", "insert", "pack", "remove", "sort", "unpack"];
const TABLE_53: &[&str] = &[
    "concat", "insert", "move", "pack", "remove", "sort", "unpack",
];
const TABLE_LUAJIT: &[&str] = &[
    "concat", "foreach", "foreachi", "getn", "insert", "maxn", "move", "remove", "sort",
];
const TABLE_LUAU: &[&str] = &[
    "clear", "clone", "concat", "create", "find", "foreach", "foreachi", "freeze", "getn",
    "insert", "isfrozen", "maxn", "move", "pack", "remove", "sort", "unpack",
];

const OS_COMMON: &[&str] = &[
    "clock",
    "date",
    "difftime",
    "execute",
    "exit",
    "getenv",
    "remove",
    "rename",
    "setlocale",
    "time",
    "tmpname",
];
const OS_LUAU: &[&str] = &["clock", "date", "difftime", "time"];

const IO_COMMON: &[&str] = &[
    "close", "flush", "input", "lines", "open", "output", "popen", "read", "stderr", "stdin",
    "stdout", "tmpfile", "type", "write",
];

const COROUTINE_51: &[&str] = &["create", "resume", "running", "status", "wrap", "yield"];
const COROUTINE_53: &[&str] = &[
    "create",
    "isyieldable",
    "resume",
    "running",
    "status",
    "wrap",
    "yield",
];
const COROUTINE_54: &[&str] = &[
    "close",
    "create",
    "isyieldable",
    "resume",
    "running",
    "status",
    "wrap",
    "yield",
];
const COROUTINE_LUAU: &[&str] = &[
    "close",
    "create",
    "isyieldable",
    "resume",
    "running",
    "status",
    "wrap",
    "yield",
];

const DEBUG_51: &[&str] = &[
    "debug",
    "getfenv",
    "gethook",
    "getinfo",
    "getlocal",
    "getmetatable",
    "getregistry",
    "getupvalue",
    "setfenv",
    "sethook",
    "setlocal",
    "setmetatable",
    "setupvalue",
    "traceback",
    "upvalueid",
    "upvaluejoin",
];
const DEBUG_52: &[&str] = &[
    "debug",
    "gethook",
    "getinfo",
    "getlocal",
    "getmetatable",
    "getregistry",
    "getupvalue",
    "getuservalue",
    "sethook",
    "setlocal",
    "setmetatable",
    "setupvalue",
    "setuservalue",
    "traceback",
    "upvalueid",
    "upvaluejoin",
];
const DEBUG_54: &[&str] = &[
    "debug",
    "gethook",
    "getinfo",
    "getlocal",
    "getmetatable",
    "getregistry",
    "getupvalue",
    "getuservalue",
    "setcstacklimit",
    "sethook",
    "setlocal",
    "setmetatable",
    "setupvalue",
    "setuservalue",
    "traceback",
    "upvalueid",
    "upvaluejoin",
];
const DEBUG_LUAU: &[&str] = &[
    "debug",
    "getmemorycategory",
    "info",
    "profilebegin",
    "profileend",
    "resetmemorycategory",
    "setmemorycategory",
    "traceback",
];

const PACKAGE_51: &[&str] = &[
    "config", "cpath", "loaded", "loaders", "loadlib", "path", "preload", "seeall",
];
const PACKAGE_52: &[&str] = &[
    "config",
    "cpath",
    "loaded",
    "loadlib",
    "path",
    "preload",
    "searchers",
    "searchpath",
];
const PACKAGE_LUAJIT: &[&str] = &[
    "config",
    "cpath",
    "loaded",
    "loaders",
    "loadlib",
    "path",
    "preload",
    "searchpath",
    "seeall",
];

const UTF8_53: &[&str] = &["char", "charpattern", "codepoint", "codes", "len", "offset"];
const UTF8_LUAU: &[&str] = &[
    "char",
    "charpattern",
    "codepoint",
    "codes",
    "graphemes",
    "len",
    "nfcnormalize",
    "nfdnormalize",
    "offset",
];

const BIT32: &[&str] = &[
    "arshift", "band", "bnot", "bor", "btest", "bxor", "extract", "lrotate", "lshift", "replace",
    "rrotate", "rshift",
];
const BIT32_LUAU: &[&str] = &[
    "arshift", "band", "bnot", "bor", "btest", "bxor", "byteswap", "countlz", "countrz", "extract",
    "lrotate", "lshift", "replace", "rrotate", "rshift",
];
const BIT_LUAJIT: &[&str] = &[
    "arshift", "band", "bnot", "bor", "bswap", "bxor", "lshift", "rol", "ror", "rshift", "tobit",
    "tohex",
];
const JIT: &[&str] = &[
    "arch",
    "attach",
    "flush",
    "off",
    "on",
    "opt",
    "os",
    "security",
    "status",
    "version",
    "version_num",
];
const FFI: &[&str] = &[
    "C", "abi", "alignof", "arch", "cast", "cdef", "copy", "errno", "fill", "gc", "istype", "load",
    "metatype", "new", "offsetof", "os", "sizeof", "string", "typeinfo", "typeof",
];
const BUFFER: &[&str] = &[
    "copy",
    "create",
    "fill",
    "fromstring",
    "len",
    "readbits",
    "readf32",
    "readf64",
    "readi16",
    "readi32",
    "readi8",
    "readstring",
    "readu16",
    "readu32",
    "readu8",
    "tostring",
    "writebits",
    "writef32",
    "writef64",
    "writei16",
    "writei32",
    "writei8",
    "writestring",
    "writeu16",
    "writeu32",
    "writeu8",
];
const VECTOR: &[&str] = &[
    "abs",
    "angle",
    "ceil",
    "clamp",
    "create",
    "cross",
    "dot",
    "floor",
    "lerp",
    "magnitude",
    "max",
    "min",
    "normalize",
    "one",
    "sign",
    "zero",
];
const TASK: &[&str] = &[
    "cancel",
    "defer",
    "delay",
    "desynchronize",
    "spawn",
    "synchronize",
    "wait",
];

/// Roblox Luau bare globals that are functions, not constructors.
///
/// `typeof` is included so the Luau catalog is complete; the name is filtered
/// from suggestions because it is reserved by [`BINDING_KEYWORDS`].
const LUAU_GLOBALS: &[&str] = &[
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MemberKind {
    Function,
    Value,
    Handle,
    Scalar,
    Constructor,
    Table,
}

fn contains(sorted: &[&str], value: &str) -> bool {
    sorted.binary_search(&value).is_ok()
}

fn member_in(table: &str, member: &str, dialect: Dialect) -> bool {
    if dialect == Dialect::Default {
        return ALL_DIALECTS
            .iter()
            .all(|dialect| concrete_member_in(table, member, *dialect));
    }
    concrete_member_in(table, member, dialect)
}

#[allow(clippy::too_many_lines)]
fn concrete_member_in(table: &str, member: &str, dialect: Dialect) -> bool {
    match table {
        "math" => match dialect {
            Dialect::Lua51 | Dialect::Lua52 | Dialect::LuaJit => {
                contains(MATH_COMMON, member) || contains(MATH_51, member)
            }
            Dialect::Lua53 | Dialect::Lua54 => {
                contains(MATH_COMMON, member) || contains(MATH_53, member)
            }
            Dialect::Luau => contains(MATH_LUAU, member),
            Dialect::Default => false,
        },
        "string" => match dialect {
            Dialect::Lua51 | Dialect::Lua52 | Dialect::LuaJit => contains(STRING_COMMON, member),
            Dialect::Lua53 | Dialect::Lua54 => {
                contains(STRING_COMMON, member) || contains(STRING_53, member)
            }
            Dialect::Luau => contains(STRING_COMMON, member) || contains(STRING_LUAU, member),
            Dialect::Default => false,
        },
        "table" => match dialect {
            Dialect::Lua51 => contains(TABLE_51, member),
            Dialect::Lua52 => contains(TABLE_52, member),
            Dialect::Lua53 | Dialect::Lua54 => contains(TABLE_53, member),
            Dialect::LuaJit => contains(TABLE_LUAJIT, member),
            Dialect::Luau => contains(TABLE_LUAU, member),
            Dialect::Default => false,
        },
        "os" => match dialect {
            Dialect::Lua51 | Dialect::Lua52 | Dialect::Lua53 | Dialect::Lua54 | Dialect::LuaJit => {
                contains(OS_COMMON, member)
            }
            Dialect::Luau => contains(OS_LUAU, member),
            Dialect::Default => false,
        },
        "io" => match dialect {
            Dialect::Lua51 | Dialect::Lua52 | Dialect::Lua53 | Dialect::Lua54 | Dialect::LuaJit => {
                contains(IO_COMMON, member)
            }
            Dialect::Luau | Dialect::Default => false,
        },
        "coroutine" => match dialect {
            Dialect::Lua51 | Dialect::Lua52 => contains(COROUTINE_51, member),
            Dialect::Lua53 | Dialect::LuaJit => contains(COROUTINE_53, member),
            Dialect::Lua54 => contains(COROUTINE_54, member),
            Dialect::Luau => contains(COROUTINE_LUAU, member),
            Dialect::Default => false,
        },
        "debug" => match dialect {
            Dialect::Lua51 | Dialect::LuaJit => contains(DEBUG_51, member),
            Dialect::Lua52 | Dialect::Lua53 => contains(DEBUG_52, member),
            Dialect::Lua54 => contains(DEBUG_54, member),
            Dialect::Luau => contains(DEBUG_LUAU, member),
            Dialect::Default => false,
        },
        "package" => match dialect {
            Dialect::Lua51 => contains(PACKAGE_51, member),
            Dialect::Lua52 | Dialect::Lua53 | Dialect::Lua54 => contains(PACKAGE_52, member),
            Dialect::LuaJit => contains(PACKAGE_LUAJIT, member),
            Dialect::Luau | Dialect::Default => false,
        },
        "utf8" => match dialect {
            Dialect::Lua53 | Dialect::Lua54 => contains(UTF8_53, member),
            Dialect::Luau => contains(UTF8_LUAU, member),
            _ => false,
        },
        "bit32" => match dialect {
            Dialect::Lua52 | Dialect::Lua53 => contains(BIT32, member),
            Dialect::Luau => contains(BIT32_LUAU, member),
            _ => false,
        },
        "bit" => dialect == Dialect::LuaJit && contains(BIT_LUAJIT, member),
        "jit" => dialect == Dialect::LuaJit && contains(JIT, member),
        "ffi" => dialect == Dialect::LuaJit && contains(FFI, member),
        "buffer" => dialect == Dialect::Luau && contains(BUFFER, member),
        "vector" => dialect == Dialect::Luau && contains(VECTOR, member),
        "task" => dialect == Dialect::Luau && contains(TASK, member),
        _ => false,
    }
}

fn concrete_table_in(table: &str, dialect: Dialect) -> bool {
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

fn table_in(table: &str, dialect: Dialect) -> bool {
    if dialect == Dialect::Default {
        ALL_DIALECTS
            .iter()
            .all(|dialect| concrete_table_in(table, *dialect))
    } else {
        concrete_table_in(table, dialect)
    }
}

fn lua_global_candidate(name: &str) -> bool {
    (DEFAULT.contains(&name) && !matches!(name, "arg" | "_G" | "_VERSION"))
        || matches!(name, "rawlen" | "warn")
}

fn concrete_lua_global_in(name: &str, dialect: Dialect) -> bool {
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

fn lua_global_in(name: &str, dialect: Dialect) -> bool {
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

fn luau_global_in(name: &str, dialect: Dialect) -> bool {
    dialect == Dialect::Luau && LUAU_GLOBALS.contains(&name)
}

fn bare_global_in(name: &str, dialect: Dialect) -> bool {
    table_in(name, dialect) || lua_global_in(name, dialect) || luau_global_in(name, dialect)
}

fn bare_candidate(
    context: &MatchContext<'_, '_>,
    identifier: &Identifier,
    name: &str,
) -> Option<CandidateMatch> {
    if BINDING_KEYWORDS.contains(&name) || !bare_global_in(name, context.model.dialect()) {
        return None;
    }
    if !context
        .model
        .identifier_resolves_to_global(identifier, name)
        || !context.model.global_binding_is_stable(name)
    {
        return None;
    }
    Some(plain(
        name.to_owned(),
        CandidateOrigin::Exact,
        NameKind::Default,
    ))
}

fn match_identifier(
    context: &MatchContext<'_, '_>,
    identifier: &Identifier,
) -> Option<CandidateMatch> {
    STDLIB_TABLES
        .iter()
        .copied()
        .find_map(|name| bare_candidate(context, identifier, name))
        .or_else(|| {
            DEFAULT
                .iter()
                .copied()
                .find_map(|name| bare_candidate(context, identifier, name))
        })
        .or_else(|| {
            ["rawlen", "warn"]
                .iter()
                .copied()
                .find_map(|name| bare_candidate(context, identifier, name))
        })
        .or_else(|| {
            LUAU_GLOBALS
                .iter()
                .copied()
                .find_map(|name| bare_candidate(context, identifier, name))
        })
}

fn member_kind(table: &str, member: &str, dialect: Dialect) -> Option<MemberKind> {
    if !member_in(table, member, dialect) {
        return None;
    }
    let kind = match (table, member) {
        ("math", "huge" | "pi" | "maxinteger" | "mininteger") => MemberKind::Scalar,
        ("utf8", "charpattern") => MemberKind::Scalar,
        ("package", "config" | "cpath" | "path") => MemberKind::Scalar,
        ("package", "loaded" | "loaders" | "preload" | "searchers") => MemberKind::Table,
        ("jit", "arch" | "os" | "version" | "version_num") => MemberKind::Scalar,
        ("jit", "opt") => MemberKind::Table,
        ("ffi", "C") => MemberKind::Table,
        ("ffi", "arch" | "os") => MemberKind::Scalar,
        ("ffi", "load" | "metatype" | "new") => MemberKind::Constructor,
        ("io", "open" | "popen" | "tmpfile") => MemberKind::Constructor,
        ("io", "stderr" | "stdin" | "stdout") => MemberKind::Handle,
        ("buffer", "create" | "fromstring") => MemberKind::Constructor,
        ("table", "clone" | "create") => MemberKind::Constructor,
        ("vector", "create") => MemberKind::Constructor,
        ("coroutine", "create") => MemberKind::Constructor,
        ("package", "loadlib") => MemberKind::Constructor,
        ("vector", "one" | "zero") => MemberKind::Value,
        _ => MemberKind::Function,
    };
    Some(kind)
}

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    match unwrap_expression(expression) {
        Expression::Field(field) => {
            let identifier = direct_identifier(field.get_prefix())?;
            let table = STDLIB_TABLES.iter().copied().find(|table| {
                context
                    .model
                    .identifier_resolves_to_global(identifier, table)
            })?;
            if !context.model.global_table_is_stable(table) {
                return None;
            }
            let member = field.get_field().get_name().as_str();
            match member_kind(table, member, context.model.dialect())? {
                MemberKind::Function | MemberKind::Value | MemberKind::Handle => Some(plain(
                    member.to_owned(),
                    CandidateOrigin::Exact,
                    NameKind::Default,
                )),
                MemberKind::Scalar | MemberKind::Constructor | MemberKind::Table => None,
            }
        }
        Expression::Identifier(identifier) => match_identifier(context, identifier),
        _ => None,
    }
}

#[cfg(test)]
mod test {
    use super::*;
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
    fn stdlib_expression_routing_covers_handles_and_tables() {
        let (block, model) = Parser::default()
            .luau()
            .parse_analyzed("local a = math.floor\nlocal b = string.format")
            .expect("Luau function aliases must analyze");
        let suggestions = crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("Luau function aliases must suggest");
        assert!(
            suggestions
                .iter()
                .any(|suggestion| suggestion.suggested_name == "floor"),
            "{suggestions:?}"
        );
        assert!(
            suggestions
                .iter()
                .any(|suggestion| suggestion.suggested_name == "format"),
            "{suggestions:?}"
        );

        let (block, model) = Parser::default()
            .dialect(Dialect::LuaJit)
            .parse_analyzed("local a = io.stdout")
            .expect("LuaJIT handle program must analyze");
        let suggestions = crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("LuaJIT handle alias must suggest");
        assert!(suggestions
            .iter()
            .any(|suggestion| suggestion.suggested_name == "stdout"));

        let (block, model) = Parser::default()
            .dialect(Dialect::Lua54)
            .parse_analyzed("local a = package.loaded")
            .expect("Lua 5.4 table program must analyze");
        let suggestions = crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("table member must fail closed");
        assert!(suggestions.is_empty(), "{suggestions:?}");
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
            Some(MemberKind::Value)
        );
        assert_eq!(
            member_kind("vector", "create", Dialect::Luau),
            Some(MemberKind::Constructor)
        );
    }

    #[test]
    fn every_catalog_member_has_a_classification() {
        for (table, members, dialect) in [
            ("math", MATH_COMMON, Dialect::Lua51),
            ("math", MATH_51, Dialect::Lua51),
            ("math", MATH_53, Dialect::Lua53),
            ("math", MATH_LUAU, Dialect::Luau),
            ("string", STRING_COMMON, Dialect::Lua51),
            ("string", STRING_53, Dialect::Lua53),
            ("string", STRING_LUAU, Dialect::Luau),
            ("table", TABLE_51, Dialect::Lua51),
            ("table", TABLE_52, Dialect::Lua52),
            ("table", TABLE_53, Dialect::Lua53),
            ("table", TABLE_LUAJIT, Dialect::LuaJit),
            ("table", TABLE_LUAU, Dialect::Luau),
            ("os", OS_COMMON, Dialect::Lua51),
            ("os", OS_LUAU, Dialect::Luau),
            ("io", IO_COMMON, Dialect::Lua51),
            ("coroutine", COROUTINE_51, Dialect::Lua51),
            ("coroutine", COROUTINE_53, Dialect::Lua53),
            ("coroutine", COROUTINE_54, Dialect::Lua54),
            ("coroutine", COROUTINE_LUAU, Dialect::Luau),
            ("debug", DEBUG_51, Dialect::Lua51),
            ("debug", DEBUG_52, Dialect::Lua52),
            ("debug", DEBUG_54, Dialect::Lua54),
            ("debug", DEBUG_LUAU, Dialect::Luau),
            ("package", PACKAGE_51, Dialect::Lua51),
            ("package", PACKAGE_52, Dialect::Lua52),
            ("package", PACKAGE_LUAJIT, Dialect::LuaJit),
            ("utf8", UTF8_53, Dialect::Lua53),
            ("utf8", UTF8_LUAU, Dialect::Luau),
            ("bit32", BIT32, Dialect::Lua52),
            ("bit32", BIT32_LUAU, Dialect::Luau),
            ("bit", BIT_LUAJIT, Dialect::LuaJit),
            ("jit", JIT, Dialect::LuaJit),
            ("ffi", FFI, Dialect::LuaJit),
            ("buffer", BUFFER, Dialect::Luau),
            ("vector", VECTOR, Dialect::Luau),
            ("task", TASK, Dialect::Luau),
        ] {
            for member in members {
                assert!(
                    member_kind(table, member, dialect).is_some(),
                    "{table}.{member} must be classified"
                );
            }
        }
    }

    #[test]
    fn every_table_is_checked_in_every_dialect() {
        for table in STDLIB_TABLES {
            for dialect in ALL_DIALECTS {
                let _ = member_kind(table, "stdout", dialect);
                let _ = member_kind(table, "floor", dialect);
            }
            let _ = member_kind(table, "stdout", Dialect::Default);
        }
        assert_eq!(member_kind("unknown", "member", Dialect::Lua51), None);
        assert!(!concrete_member_in("math", "floor", Dialect::Default));
    }

    #[test]
    fn every_catalog_is_sorted_and_unique() {
        for table in [
            MATH_COMMON,
            MATH_51,
            MATH_53,
            MATH_LUAU,
            STRING_COMMON,
            STRING_53,
            STRING_LUAU,
            TABLE_51,
            TABLE_52,
            TABLE_53,
            TABLE_LUAJIT,
            TABLE_LUAU,
            OS_COMMON,
            OS_LUAU,
            IO_COMMON,
            COROUTINE_51,
            COROUTINE_53,
            COROUTINE_54,
            COROUTINE_LUAU,
            DEBUG_51,
            DEBUG_52,
            DEBUG_54,
            DEBUG_LUAU,
            PACKAGE_51,
            PACKAGE_52,
            PACKAGE_LUAJIT,
            UTF8_53,
            UTF8_LUAU,
            BIT32,
            BIT32_LUAU,
            BIT_LUAJIT,
            JIT,
            FFI,
            BUFFER,
            VECTOR,
            TASK,
            LUAU_GLOBALS,
        ] {
            assert!(table.windows(2).all(|pair| pair[0] < pair[1]));
        }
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
            ("coroutine.close", Dialect::Luau, Some("close")),
            ("coroutine.close", Dialect::Lua53, None),
            ("coroutine.close", Dialect::Lua54, Some("close")),
            ("coroutine.close", Dialect::Default, None),
            (
                "debug.getmemorycategory",
                Dialect::Luau,
                Some("getmemorycategory"),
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
        for table in STDLIB_TABLES {
            for dialect in ALL_DIALECTS {
                let _ = table_in(table, dialect);
            }
            let _ = table_in(table, Dialect::Default);
        }
        for name in DEFAULT {
            assert_eq!(
                lua_global_candidate(name),
                !matches!(name, "arg" | "_G" | "_VERSION"),
                "`{name}`"
            );
            let _ = lua_global_in(name, Dialect::Default);
        }
        for name in ["rawlen", "warn"] {
            assert!(lua_global_candidate(name), "`{name}`");
            let _ = lua_global_in(name, Dialect::Default);
        }
        for name in ["Vector3", "not_a_global"] {
            assert!(!lua_global_candidate(name), "`{name}`");
        }
        for dialect in [
            Dialect::Lua51,
            Dialect::Lua52,
            Dialect::Lua53,
            Dialect::Lua54,
        ] {
            for name in ["print", "rawlen", "warn", "unpack"] {
                let _ = concrete_lua_global_in(name, dialect);
            }
        }
        assert!(concrete_lua_global_in("print", Dialect::Luau));
        assert!(!concrete_lua_global_in("print", Dialect::Default));
        assert!(!concrete_table_in("unknown", Dialect::Lua51));
        assert!(!luau_global_in("wait", Dialect::Default));
        assert!(luau_global_in("wait", Dialect::Luau));
    }
}
