//! Rule 8: compound property reads on tracked, clean Instances.

use crate::nodes::Expression;

use super::names::clean_receiver;
use super::support::{direct_identifier, unwrap_expression};
use super::MatchContext;

const STRUCTURAL_PROPERTIES: &[&str] = &["Parent", "Name", "ClassName"];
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

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<String> {
    let Expression::Field(field) = unwrap_expression(expression) else {
        return None;
    };
    let identifier = direct_identifier(field.get_prefix())?;
    let receiver_name = context.receiver_stem(identifier)?;
    if !clean_receiver(&receiver_name) {
        return None;
    }

    let instance = context.tracker.infer_identifier(identifier)?;
    if !instance.is_instance() || instance.is_data_model() {
        return None;
    }

    let property = field.get_field().get_name().as_str();
    if property == "new"
        || STRUCTURAL_PROPERTIES.contains(&property)
        || UI_PROPERTIES.contains(&property)
        || is_all_caps(property)
    {
        return None;
    }

    context.compound_name(&receiver_name, property)
}

fn is_all_caps(name: &str) -> bool {
    name.chars()
        .any(|character| character.is_ascii_alphabetic())
        && !name.chars().any(|character| character.is_ascii_lowercase())
}
