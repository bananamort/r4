//! Closed Roblox engine API property matching and shared instance member
//! extraction (covering both dot and constant-string bracket syntax).

use crate::nodes::Expression;
use crate::semantic::SymbolId;

use super::super::support::{direct_identifier, member_access};
use super::super::tracker::KnownInstance;
use super::super::{MatchContext, PropertyMatch};
use super::catalog::is_roblox_api_property;

const STRUCTURAL_PROPERTIES: &[&str] = &["Parent", "Name", "ClassName"];
const CONSTRUCTOR_PROPERTIES: &[&str] = &["new", "create", "clone", "init"];
const UI_PROPERTIES: &[&str] = &[
    "BackgroundColor3",
    "BackgroundTransparency",
    "Text",
    "TextColor3",
    "TextTransparency",
    "TextSize",
    "TextScaled",
    "Font",
    "AbsoluteSize",
    "AbsolutePosition",
    "Visible",
    "Image",
    "ImageColor3",
    "ImageTransparency",
    "AnchorPoint",
];

/// Extracts an eligible `(receiver_symbol, instance, member_name)` tuple on a
/// tracked non-`DataModel` instance, filtering structural, UI, constructor, and
/// all-caps properties.
pub(crate) fn extract_instance_member(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<(SymbolId, KnownInstance, String)> {
    let (prefix, property) = member_access(expression)?;
    let identifier = direct_identifier(prefix)?;
    let receiver = context.model.resolve_identifier(identifier)?;

    let instance = context.tracker.infer_identifier(identifier)?;
    if !instance.is_any_instance() || instance.is_data_model() {
        return None;
    }

    if CONSTRUCTOR_PROPERTIES.contains(&property.as_str())
        || STRUCTURAL_PROPERTIES.contains(&property.as_str())
        || UI_PROPERTIES.contains(&property.as_str())
        || is_all_caps(&property)
    {
        return None;
    }
    Some((receiver, instance, property))
}

/// Matches only closed Roblox API-dump properties.
pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<PropertyMatch> {
    let (receiver, _, property) = extract_instance_member(context, expression)?;
    is_roblox_api_property(&property).then_some(PropertyMatch {
        receiver,
        property,
        exact: true,
    })
}

fn is_all_caps(name: &str) -> bool {
    name.chars()
        .any(|character| character.is_ascii_alphabetic())
        && !name.chars().any(|character| character.is_ascii_lowercase())
}

#[cfg(test)]
mod test {
    use super::super::catalog::{
        is_roblox_api_event, is_roblox_api_method, ROBLOX_API_EVENTS, ROBLOX_API_METHODS,
        ROBLOX_API_PROPERTIES,
    };
    use super::*;
    use crate::rules::test_support::analyze_luau_with_tokens;

    #[test]
    fn api_property_and_method_catalogs_are_closed_sorted_and_clean() {
        assert!(ROBLOX_API_PROPERTIES
            .windows(2)
            .all(|pair| pair[0] < pair[1]));
        assert!(ROBLOX_API_METHODS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(ROBLOX_API_EVENTS.windows(2).all(|pair| pair[0] < pair[1]));
        for event in [
            "Touched",
            "PlayerAdded",
            "CharacterAdded",
            "OnServerEvent",
            "Heartbeat",
        ] {
            assert!(
                is_roblox_api_event(event),
                "`{event}` must be in ROBLOX_API_EVENTS"
            );
        }
        assert!(!is_roblox_api_event("Handle"));
        for property in [
            "CastShadow",
            "AssemblyLinearVelocity",
            "WalkSpeed",
            "CFrame",
            "Position",
            "Health",
            "Adornee",
            "MaxActivationDistance",
        ] {
            assert!(
                is_roblox_api_property(property),
                "`{property}` must be an API property"
            );
        }
        for method in [
            "FindFirstChild",
            "FindFirstChildOfClass",
            "WaitForChild",
            "Clone",
            "Destroy",
            "GetChildren",
            "IsA",
            "FindPartsInRegion3",
            "Kick",
        ] {
            assert!(
                is_roblox_api_method(method),
                "`{method}` must be an API method"
            );
        }
        for rejected in [
            "Foo",
            "SelectableButton",
            "NotARealProperty",
            "XtpConfig",
            "Variaveis",
            "Yelp",
            "Util",
            "Args",
            "WsBVisible",
            "ABSActive",
        ] {
            assert!(
                !is_roblox_api_property(rejected),
                "`{rejected}` must not be in the closed API property catalog"
            );
        }
    }

    #[test]
    fn bracket_indexed_api_properties_match_dot_syntax() {
        let (block, model) = analyze_luau_with_tokens(
            "local humanoid: Humanoid = nil\nlocal a = humanoid['WalkSpeed']",
        );
        let suggestions = crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("bracket API property must suggest");
        assert_eq!(
            suggestions
                .iter()
                .find(|item| item.current_name == "a")
                .map(|item| item.suggested_name.as_str()),
            Some("humanoidWalkSpeed")
        );
    }
}
