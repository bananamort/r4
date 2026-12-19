//! `io.*` standard-library family (uniformly prefixed: `ioLines`, `ioStdout`,
//! `ioWrite`).

use crate::parser::Dialect;

use super::{contains, MemberKind, NamingPolicy};

pub(super) const POLICY: NamingPolicy = NamingPolicy::Prefixed;

pub(super) const COMMON: &[&str] = &[
    "close", "flush", "input", "lines", "open", "output", "popen", "read", "stderr", "stdin",
    "stdout", "tmpfile", "type", "write",
];

pub(super) fn member_in(member: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Lua51 | Dialect::Lua52 | Dialect::Lua53 | Dialect::Lua54 | Dialect::LuaJit => {
            contains(COMMON, member)
        }
        Dialect::Luau | Dialect::Default => false,
    }
}

pub(super) fn kind(member: &str) -> MemberKind {
    match member {
        "open" | "popen" | "tmpfile" => MemberKind::Constructor,
        "stderr" | "stdin" | "stdout" => MemberKind::Handle,
        _ => MemberKind::Function,
    }
}
