//! `table.*` standard-library family (uniformly prefixed: `tableInsert`,
//! `tableRemove`, `tableConcat`, `tableSort`).

use crate::parser::Dialect;

use super::{contains, MemberKind, NamingPolicy};

pub(super) const POLICY: NamingPolicy = NamingPolicy::Prefixed;

pub(super) const LUA_51: &[&str] = &[
    "concat", "foreach", "foreachi", "getn", "insert", "maxn", "remove", "sort",
];
pub(super) const LUA_52: &[&str] = &["concat", "insert", "pack", "remove", "sort", "unpack"];
pub(super) const LUA_53: &[&str] = &[
    "concat", "insert", "move", "pack", "remove", "sort", "unpack",
];
pub(super) const LUAJIT: &[&str] = &[
    "concat", "foreach", "foreachi", "getn", "insert", "maxn", "move", "remove", "sort",
];
pub(super) const LUAU: &[&str] = &[
    "clear", "clone", "concat", "create", "find", "foreach", "foreachi", "freeze", "getn",
    "insert", "isfrozen", "maxn", "move", "pack", "remove", "sort", "unpack",
];

pub(super) fn member_in(member: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Lua51 => contains(LUA_51, member),
        Dialect::Lua52 => contains(LUA_52, member),
        Dialect::Lua53 | Dialect::Lua54 => contains(LUA_53, member),
        Dialect::LuaJit => contains(LUAJIT, member),
        Dialect::Luau => contains(LUAU, member),
        Dialect::Default => false,
    }
}

pub(super) fn kind(member: &str) -> MemberKind {
    match member {
        "clone" | "create" => MemberKind::Constructor,
        _ => MemberKind::Function,
    }
}
