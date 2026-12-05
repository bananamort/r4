//! Rule 8: compound property reads on tracked, clean Instances.

use crate::nodes::Expression;
use crate::semantic::SymbolId;

use super::support::{direct_identifier, unwrap_expression};
use super::MatchContext;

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

/// A property read whose final name depends on the receiver's final name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PropertyMatch {
    pub(crate) receiver: SymbolId,
    pub(crate) property: String,
}

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<PropertyMatch> {
    let Expression::Field(field) = unwrap_expression(expression) else {
        return None;
    };
    let identifier = direct_identifier(field.get_prefix())?;
    let receiver = context.model.resolve_identifier(identifier)?;

    let instance = context.tracker.infer_identifier(identifier)?;
    if !instance.is_instance() || instance.is_data_model() {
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

    Some(PropertyMatch {
        receiver,
        property: property.to_owned(),
    })
}

fn is_all_caps(name: &str) -> bool {
    name.chars()
        .any(|character| character.is_ascii_alphabetic())
        && !name.chars().any(|character| character.is_ascii_lowercase())
}
