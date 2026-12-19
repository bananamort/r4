//! Dialect-specific runtime tables (`utf8`, `buffer`, `vector`, `package`,
//! `jit`, `ffi`).

use crate::parser::Dialect;

use super::{contains, MemberKind, NamingPolicy};

pub(super) const POLICY: NamingPolicy = NamingPolicy::Prefixed;

pub(super) const PACKAGE_51: &[&str] = &[
    "config", "cpath", "loaded", "loaders", "loadlib", "path", "preload", "seeall",
];
pub(super) const PACKAGE_52: &[&str] = &[
    "config",
    "cpath",
    "loaded",
    "loadlib",
    "path",
    "preload",
    "searchers",
    "searchpath",
];
pub(super) const PACKAGE_LUAJIT: &[&str] = &[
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
pub(super) const UTF8_53: &[&str] = &["char", "charpattern", "codepoint", "codes", "len", "offset"];
pub(super) const UTF8_LUAU: &[&str] = &[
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
pub(super) const JIT: &[&str] = &[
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
pub(super) const FFI: &[&str] = &[
    "C", "abi", "alignof", "arch", "cast", "cdef", "copy", "errno", "fill", "gc", "istype", "load",
    "metatype", "new", "offsetof", "os", "sizeof", "string", "typeinfo", "typeof",
];
pub(super) const BUFFER: &[&str] = &[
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
pub(super) const VECTOR: &[&str] = &[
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

pub(super) fn member_in(table: &str, member: &str, dialect: Dialect) -> bool {
    match table {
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
        "jit" => dialect == Dialect::LuaJit && contains(JIT, member),
        "ffi" => dialect == Dialect::LuaJit && contains(FFI, member),
        "buffer" => dialect == Dialect::Luau && contains(BUFFER, member),
        _ => dialect == Dialect::Luau && contains(VECTOR, member),
    }
}

pub(super) fn kind(table: &str, member: &str) -> MemberKind {
    match (table, member) {
        ("utf8", "charpattern") => MemberKind::Scalar,
        ("package", "config" | "cpath" | "path") => MemberKind::Scalar,
        ("package", "loaded" | "loaders" | "preload" | "searchers") => MemberKind::Table,
        ("package", "loadlib") => MemberKind::Constructor,
        ("jit", "arch" | "os" | "version" | "version_num") => MemberKind::Scalar,
        ("jit", "opt") => MemberKind::Table,
        ("ffi", "C") => MemberKind::Table,
        ("ffi", "arch" | "os") => MemberKind::Scalar,
        ("ffi", "load" | "metatype" | "new") => MemberKind::Constructor,
        ("buffer", "create" | "fromstring") => MemberKind::Constructor,
        ("vector", "create") => MemberKind::Constructor,
        ("vector", "one" | "zero") => MemberKind::Scalar,
        _ => MemberKind::Function,
    }
}
