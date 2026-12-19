//! Luau `task.*` scheduling library family (uniformly prefixed: `taskWait`,
//! `taskSpawn`, `taskDefer`).

use crate::parser::Dialect;

use super::{contains, NamingPolicy};

pub(super) const POLICY: NamingPolicy = NamingPolicy::Prefixed;

pub(super) const ALL: &[&str] = &[
    "cancel",
    "defer",
    "delay",
    "desynchronize",
    "spawn",
    "synchronize",
    "wait",
];

pub(super) fn member_in(member: &str, dialect: Dialect) -> bool {
    dialect == Dialect::Luau && contains(ALL, member)
}
