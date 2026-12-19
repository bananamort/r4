//! `math.*` standard-library family (uniformly bare names like `floor`, `abs`).

use crate::parser::Dialect;

use super::{contains, MemberKind, NamingPolicy};

pub(super) const POLICY: NamingPolicy = NamingPolicy::Bare;

pub(super) const COMMON: &[&str] = &[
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
pub(super) const LUA_51: &[&str] = &[
    "atan2", "cosh", "frexp", "ldexp", "log10", "pow", "sinh", "tanh",
];
pub(super) const LUA_53: &[&str] = &["maxinteger", "mininteger", "tointeger", "type", "ult"];
pub(super) const LUAU: &[&str] = &[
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

pub(super) fn member_in(member: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Lua51 | Dialect::Lua52 | Dialect::LuaJit => {
            contains(COMMON, member) || contains(LUA_51, member)
        }
        Dialect::Lua53 | Dialect::Lua54 => contains(COMMON, member) || contains(LUA_53, member),
        Dialect::Luau => contains(LUAU, member),
        Dialect::Default => false,
    }
}

pub(super) fn kind(member: &str) -> MemberKind {
    match member {
        "huge" | "pi" | "maxinteger" | "mininteger" => MemberKind::Scalar,
        _ => MemberKind::Function,
    }
}
