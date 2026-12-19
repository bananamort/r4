//! Strict `or` fallback chains where every branch agrees.

use crate::nodes::{BinaryOperator, Expression};

use super::support::unwrap_expression;
use super::{CandidateMatch, MatchContext};

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Binary(binary) = unwrap_expression(expression) else {
        return None;
    };
    if binary.operator() != BinaryOperator::Or {
        return None;
    }

    let mut branches = Vec::new();
    flatten(expression, &mut branches);
    if branches.len() < 2 {
        return None;
    }

    let mut agreed = None;
    for branch in branches {
        let candidate = context.match_core_candidate(branch)?;
        match &agreed {
            Some(existing) if !branches_agree(context, &candidate, existing) => return None,
            Some(_) => {}
            None => agreed = Some(candidate),
        }
    }
    agreed
}

fn branches_agree(
    context: &MatchContext<'_, '_>,
    candidate: &CandidateMatch,
    existing: &CandidateMatch,
) -> bool {
    match (candidate, existing) {
        (CandidateMatch::Property(left), CandidateMatch::Property(right)) => left == right,
        (
            CandidateMatch::Plain { .. }
            | CandidateMatch::Qualified(_)
            | CandidateMatch::ChildLookup(_),
            CandidateMatch::Plain { .. }
            | CandidateMatch::Qualified(_)
            | CandidateMatch::ChildLookup(_),
        ) => {
            let left = context.format_match(candidate);
            let right = context.format_match(existing);
            left.is_some() && left == right
        }
        _ => false,
    }
}

fn flatten<'a>(expression: &'a Expression, branches: &mut Vec<&'a Expression>) {
    let expression = unwrap_expression(expression);
    if let Expression::Binary(binary) = expression {
        if binary.operator() == BinaryOperator::Or {
            flatten(binary.left(), branches);
            flatten(binary.right(), branches);
            return;
        }
    }
    branches.push(expression);
}
