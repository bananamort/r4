//! `coroutine.*` standard-library family (uniformly prefixed: `coroutineWrap`,
//! `coroutineClose`, `coroutineResume`).

use crate::parser::Dialect;

use super::{contains, MemberKind, NamingPolicy};

pub(super) const POLICY: NamingPolicy = NamingPolicy::Prefixed;

pub(super) const LUA_51: &[&str] = &["create", "resume", "running", "status", "wrap", "yield"];
pub(super) const LUA_53: &[&str] = &[
    "create",
    "isyieldable",
    "resume",
    "running",
    "status",
    "wrap",
    "yield",
];
pub(super) const LUA_54: &[&str] = &[
    "close",
    "create",
    "isyieldable",
    "resume",
    "running",
    "status",
    "wrap",
    "yield",
];
pub(super) const LUAU: &[&str] = &[
    "close",
    "create",
    "isyieldable",
    "resume",
    "running",
    "status",
    "wrap",
    "yield",
];

pub(super) fn member_in(member: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Lua51 | Dialect::Lua52 => contains(LUA_51, member),
        Dialect::Lua53 | Dialect::LuaJit => contains(LUA_53, member),
        Dialect::Lua54 => contains(LUA_54, member),
        Dialect::Luau => contains(LUAU, member),
        Dialect::Default => false,
    }
}

pub(super) fn kind(member: &str) -> MemberKind {
    if member == "create" {
        MemberKind::Constructor
    } else {
        MemberKind::Function
    }
}
