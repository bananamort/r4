//! Closed language and Roblox engine specifications.
//!
//! Modules here depend solely on closed specifications (`catalog`, `stdlib`,
//! `getters`, `callbacks`, `services`, `classes`) and never import `open/` or
//! `sanitize/`.

pub(crate) mod callbacks;
pub(crate) mod catalog;
pub(crate) mod classes;
pub(crate) mod getters;
pub(crate) mod properties;
pub(crate) mod services;
pub(crate) mod stdlib;

use crate::nodes::Expression;

use super::{CandidateMatch, MatchContext};

pub(crate) fn match_plain(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    services::match_expression(context, expression)
        .or_else(|| classes::match_expression(context, expression))
        .or_else(|| getters::match_expression(context, expression))
        .or_else(|| stdlib::match_expression(context, expression))
}
