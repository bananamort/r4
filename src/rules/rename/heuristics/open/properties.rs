//! Open property reads on tracked non-`DataModel` instances.

use crate::nodes::Expression;

use super::super::exact::catalog::is_roblox_api_property;
use super::super::exact::properties::extract_instance_property;
use super::super::{MatchContext, PropertyMatch};

/// Matches non-API properties so compound formatting validates them through `sanitize`.
pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<PropertyMatch> {
    let (receiver, property) = extract_instance_property(context, expression)?;
    (!is_roblox_api_property(property)).then(|| PropertyMatch {
        receiver,
        property: property.to_owned(),
        exact: false,
    })
}
