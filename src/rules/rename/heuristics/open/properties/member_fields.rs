//! Compound non-API member field reads on typed non-container instances
//! (`localPlayer.PlayerScripts` -> `localPlayerScripts`,
//! `selectable.SelectableButton` -> `selectableButton`).

use crate::semantic::SymbolId;

use super::super::super::{CandidateMatch, PropertyMatch};

pub(super) fn match_member(receiver: SymbolId, property: String) -> CandidateMatch {
    CandidateMatch::Property(PropertyMatch {
        receiver,
        property,
        exact: false,
    })
}
