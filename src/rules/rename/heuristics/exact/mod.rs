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

use crate::nodes::{Expression, Identifier};
use crate::semantic::{SemanticModel, SymbolKind};

use super::{CandidateMatch, MatchContext};

/// Whether an actual engine class satisfies the expected class.
///
/// Most matches are exact; only the audited `BasePart` family expands to its
/// concrete part classes.
pub(crate) fn class_matches(actual: Option<&str>, expected: &str) -> bool {
    let Some(actual) = actual else {
        return false;
    };
    actual == expected
        || (expected == "BasePart"
            && matches!(
                actual,
                "Seat"
                    | "VehicleSeat"
                    | "SpawnLocation"
                    | "WedgePart"
                    | "CornerWedgePart"
                    | "TrussPart"
                    | "PartOperation"
                    | "NegateOperation"
                    | "IntersectOperation"
                    | "Terrain"
                    | "Part"
                    | "MeshPart"
                    | "UnionOperation"
                    | "TriangleMeshPart"
                    | "FormFactorPart"
            ))
}

/// Resolves `identifier` to the unmodified immutable global root it denotes.
///
/// The root is resolved once so callers can test catalog membership instead of
/// rescanning the catalog for every identifier.
pub(crate) fn immutable_global_root<'a>(
    model: &'a SemanticModel,
    identifier: &Identifier,
) -> Option<&'a str> {
    let symbol = model.resolve_identifier(identifier)?;
    let root = model.try_immutable_alias_root(symbol)?;
    let root = model.symbol(root);
    (root.kind == SymbolKind::Global && root.write_count == 0).then_some(root.name.as_str())
}

pub(crate) fn match_plain(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    services::match_expression(context, expression)
        .or_else(|| classes::match_expression(context, expression))
        .or_else(|| getters::match_expression(context, expression))
        .or_else(|| stdlib::match_expression(context, expression))
}
