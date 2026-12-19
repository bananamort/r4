//! Open user-authored string and property heuristics.

pub(crate) mod lookups;
pub(crate) mod properties;

use crate::nodes::Expression;

use super::{CandidateMatch, MatchContext};

pub(crate) fn match_plain(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    lookups::match_expression(context, expression)
}
