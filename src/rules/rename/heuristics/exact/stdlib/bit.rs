//! `bit32.*` and LuaJIT `bit.*` bitwise library family (uniformly bare names
//! like `band`, `lshift`).

use crate::parser::Dialect;

use super::{contains, NamingPolicy};

pub(super) const POLICY: NamingPolicy = NamingPolicy::Bare;

pub(super) const BIT32: &[&str] = &[
    "arshift", "band", "bnot", "bor", "btest", "bxor", "extract", "lrotate", "lshift", "replace",
    "rrotate", "rshift",
];
pub(super) const BIT32_LUAU: &[&str] = &[
    "arshift", "band", "bnot", "bor", "btest", "bxor", "byteswap", "countlz", "countrz", "extract",
    "lrotate", "lshift", "replace", "rrotate", "rshift",
];
pub(super) const BIT_LUAJIT: &[&str] = &[
    "arshift", "band", "bnot", "bor", "bswap", "bxor", "lshift", "rol", "ror", "rshift", "tobit",
    "tohex",
];

pub(super) fn member_in(table: &str, member: &str, dialect: Dialect) -> bool {
    if table == "bit32" {
        match dialect {
            Dialect::Lua52 | Dialect::Lua53 => contains(BIT32, member),
            Dialect::Luau => contains(BIT32_LUAU, member),
            _ => false,
        }
    } else {
        dialect == Dialect::LuaJit && contains(BIT_LUAJIT, member)
    }
}
