//! `debug.*` standard-library family (uniformly prefixed names like
//! `debugProfilebegin`, `debugGetmetatable`).

use crate::parser::Dialect;

use super::{contains, NamingPolicy};

pub(super) const POLICY: NamingPolicy = NamingPolicy::Prefixed;

pub(super) const LUA_51: &[&str] = &[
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
pub(super) const LUA_52: &[&str] = &[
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
pub(super) const LUA_54: &[&str] = &[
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
pub(super) const LUAU: &[&str] = &[
    "debug",
    "getmemorycategory",
    "info",
    "profilebegin",
    "profileend",
    "resetmemorycategory",
    "setmemorycategory",
    "traceback",
];

pub(super) fn member_in(member: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Lua51 | Dialect::LuaJit => contains(LUA_51, member),
        Dialect::Lua52 | Dialect::Lua53 => contains(LUA_52, member),
        Dialect::Lua54 => contains(LUA_54, member),
        Dialect::Luau => contains(LUAU, member),
        Dialect::Default => false,
    }
}
