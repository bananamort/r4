//! Open user-authored string, path and property heuristics.

pub(crate) mod lookups;
pub(crate) mod properties;
pub(crate) mod requires;

use crate::nodes::Expression;

use super::{CandidateMatch, MatchContext};

pub(crate) fn match_plain(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    lookups::match_expression(context, expression)
        .or_else(|| requires::match_expression(context, expression))
}
