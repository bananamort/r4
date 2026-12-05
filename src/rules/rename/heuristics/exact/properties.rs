//! Closed Roblox engine API property matching and shared field extraction.

use crate::nodes::Expression;
use crate::semantic::SymbolId;

use super::super::support::{direct_identifier, unwrap_expression};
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

/// Extracts an eligible `(receiver_symbol, property_name)` pair on a tracked
/// non-`DataModel` instance, filtering structural, UI, constructor and
/// all-caps properties.
pub(crate) fn extract_instance_property<'a>(
    context: &MatchContext<'_, '_>,
    expression: &'a Expression,
) -> Option<(SymbolId, &'a str)> {
    let Expression::Field(field) = unwrap_expression(expression) else {
        return None;
    };
    let identifier = direct_identifier(field.get_prefix())?;
    let receiver = context.model.resolve_identifier(identifier)?;

    let instance = context.tracker.infer_identifier(identifier)?;
    if !instance.is_any_instance() || instance.is_data_model() {
        return None;
    }

    let property = field.get_field().get_name().as_str();
    if CONSTRUCTOR_PROPERTIES.contains(&property)
        || STRUCTURAL_PROPERTIES.contains(&property)
        || UI_PROPERTIES.contains(&property)
        || is_all_caps(property)
    {
        return None;
    }
    Some((receiver, property))
}

/// Matches only closed Roblox API-dump properties.
pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<PropertyMatch> {
    let (receiver, property) = extract_instance_property(context, expression)?;
    is_roblox_api_property(property).then(|| PropertyMatch {
        receiver,
        property: property.to_owned(),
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
    use super::super::catalog::ROBLOX_API_PROPERTIES;
    use super::*;

    #[test]
    fn api_property_catalog_is_closed_sorted_and_free_of_corpus_slop() {
        assert!(ROBLOX_API_PROPERTIES
            .windows(2)
            .all(|pair| pair[0] < pair[1]));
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
}
