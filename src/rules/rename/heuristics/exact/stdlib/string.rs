//! `string.*` standard-library family (uniformly prefixed: `stringFormat`,
//! `stringSub`, `stringFind`).

use crate::parser::Dialect;

use super::{contains, NamingPolicy};

pub(super) const POLICY: NamingPolicy = NamingPolicy::Prefixed;

pub(super) const COMMON: &[&str] = &[
    "byte", "char", "dump", "find", "format", "gmatch", "gsub", "len", "lower", "match", "rep",
    "reverse", "sub", "upper",
];
pub(super) const LUA_53: &[&str] = &["pack", "packsize", "unpack"];
pub(super) const LUAU: &[&str] = &["pack", "packsize", "split", "unpack"];

pub(super) fn member_in(member: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Lua51 | Dialect::Lua52 | Dialect::LuaJit => contains(COMMON, member),
        Dialect::Lua53 | Dialect::Lua54 => contains(COMMON, member) || contains(LUA_53, member),
        Dialect::Luau => contains(COMMON, member) || contains(LUAU, member),
        Dialect::Default => false,
    }
}
