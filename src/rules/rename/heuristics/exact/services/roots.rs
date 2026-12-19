//! Bare Luau engine roots (`game`, `script`, `workspace`) and bare service
//! globals (`Players`, `ReplicatedStorage`, ...).

use crate::nodes::Expression;
use crate::parser::Dialect;

use super::super::super::support::unwrap_expression;
use super::super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};
use super::super::catalog::is_roblox_service;
use super::super::immutable_global_root;

const ROBLOX_ROOTS: &[&str] = &["game", "script", "workspace"];

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Identifier(identifier) = unwrap_expression(expression) else {
        return None;
    };
    if context.model.dialect() != Dialect::Luau {
        return None;
    }
    let name = immutable_global_root(context.model, identifier)?;
    let kind = if ROBLOX_ROOTS.contains(&name) {
        NameKind::WeakRoot
    } else if is_roblox_service(name) {
        NameKind::Service
    } else {
        return None;
    };
    if !context.model.global_binding_is_stable(name) {
        return None;
    }
    Some(plain(name.to_owned(), CandidateOrigin::Exact, kind))
}
