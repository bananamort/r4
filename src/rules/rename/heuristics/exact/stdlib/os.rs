//! `os.*` standard-library family (uniformly prefixed across all members:
//! `osTime`, `osDate`, `osClock`, `osRemove`).

use crate::parser::Dialect;

use super::{contains, NamingPolicy};

pub(super) const POLICY: NamingPolicy = NamingPolicy::Prefixed;

pub(super) const COMMON: &[&str] = &[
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
pub(super) const LUAU: &[&str] = &["clock", "date", "difftime", "time"];

pub(super) fn member_in(member: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Lua51 | Dialect::Lua52 | Dialect::Lua53 | Dialect::Lua54 | Dialect::LuaJit => {
            contains(COMMON, member)
        }
        Dialect::Luau => contains(LUAU, member),
        Dialect::Default => false,
    }
}
