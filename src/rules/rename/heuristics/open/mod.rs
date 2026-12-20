//! Open user-authored string and container child heuristics.

pub(crate) mod lookups;
pub(crate) mod properties;

use crate::nodes::Expression;

use super::{CandidateMatch, MatchContext};

const ROBLOX_ROOT_NAMES: &[&str] = &["game", "script", "workspace"];
const STRUCTURAL_NAMES: &[&str] = &["classname", "name", "parent"];
const STUDIO_DEFAULT_CLASSES: &[&str] = &[
    "billboardgui",
    "bindableevent",
    "bindablefunction",
    "boolvalue",
    "brickcolorvalue",
    "cframevalue",
    "color3value",
    "folder",
    "frame",
    "imagebutton",
    "imagelabel",
    "intvalue",
    "localscript",
    "meshpart",
    "model",
    "modulescript",
    "numbervalue",
    "objectvalue",
    "part",
    "rayvalue",
    "remoteevent",
    "remotefunction",
    "screengui",
    "script",
    "scrollingframe",
    "sound",
    "stringvalue",
    "surfacegui",
    "textbutton",
    "textlabel",
    "valuebase",
    "vector3value",
];

/// Returns whether an open user string collides with an engine root, a
/// structural instance property, or a generic Studio default class name.
pub(crate) fn is_rejected_open_name(raw: &str) -> bool {
    let normalized: String = raw
        .bytes()
        .filter(|byte| byte.is_ascii_alphanumeric())
        .map(|byte| byte.to_ascii_lowercase() as char)
        .collect();
    if normalized.is_empty() {
        return false;
    }
    let key = normalized.as_str();
    ROBLOX_ROOT_NAMES.binary_search(&key).is_ok()
        || STRUCTURAL_NAMES.binary_search(&key).is_ok()
        || STUDIO_DEFAULT_CLASSES.binary_search(&key).is_ok()
}

pub(crate) fn match_plain(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    lookups::match_expression(context, expression)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn open_rejection_lists_are_sorted_and_match_normalized_names() {
        assert!(ROBLOX_ROOT_NAMES.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(STRUCTURAL_NAMES.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(STUDIO_DEFAULT_CLASSES
            .windows(2)
            .all(|pair| pair[0] < pair[1]));
        for rejected in [
            "game",
            "_Game",
            "Workspace",
            "script",
            "parent",
            "Name",
            "class_name",
            "TextButton",
            "Frame",
            "ImageLabel",
            "LocalScript",
            "RemoteEvent",
            "StringValue",
        ] {
            assert!(
                is_rejected_open_name(rejected),
                "`{rejected}` must be rejected"
            );
        }
        assert!(!is_rejected_open_name("PlayerGui"));
        assert!(!is_rejected_open_name("___"));
    }
}
