//! Open property and child reads on tracked non-`DataModel` instances.
//!
//! Closed Roblox API properties and methods fail closed here so cached engine
//! methods (`script.FindFirstChild`, `script.Clone`, `workspace.FindPartsInRegion3`)
//! never leak through as user-authored child instances.

mod container_children;
mod member_fields;

use crate::nodes::Expression;

use super::super::exact::catalog::{
    is_roblox_api_event, is_roblox_api_method, is_roblox_api_property,
};
use super::super::exact::properties::extract_instance_member;
use super::super::{CandidateMatch, MatchContext};

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let (receiver, instance, property) = extract_instance_member(context, expression)?;
    if property.starts_with('_')
        || is_roblox_api_property(&property)
        || is_roblox_api_method(&property)
        || is_roblox_api_event(&property)
    {
        return None;
    }
    container_children::match_member(&instance, &property)
        .or_else(|| Some(member_fields::match_member(receiver, property)))
}

#[cfg(test)]
mod test {
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn suggested_name(code: &str) -> Option<String> {
        let (block, model) = analyze_luau_with_tokens(code);
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("the open property test program must analyze")
            .into_iter()
            .find(|suggestion| suggestion.current_name == "a")
            .map(|suggestion| suggestion.suggested_name)
    }

    #[test]
    fn cached_roblox_api_methods_consistently_fail_closed() {
        for code in [
            "local a = script.FindFirstChild",
            "local a = script.FindFirstChildOfClass",
            "local a = script.WaitForChild",
            "local a = script.Clone",
            "local a = script.Destroy",
            "local a = script.GetChildren",
            "local a = script.IsA",
            "local a = workspace.FindPartsInRegion3",
            "local a = game:GetService(\"Players\").LocalPlayer.Kick",
            "local a = script['FindFirstChild']",
        ] {
            assert_eq!(
                suggested_name(code),
                None,
                "cached Roblox method `{code}` must fail closed"
            );
        }
    }

    #[test]
    fn container_dot_and_bracket_children_match_wait_for_child_style() {
        for (code, expected) in [
            ("local a = script.Tools", "tools"),
            ("local a = script['Tools']", "tools"),
            ("local a = script.ToolEvent", "toolEvent"),
            (
                "local ReplicatedStorage = game:GetService(\"ReplicatedStorage\")\nlocal a = ReplicatedStorage.Remotes",
                "remotes",
            ),
            (
                "local ReplicatedStorage = game:GetService(\"ReplicatedStorage\")\nlocal a = ReplicatedStorage['Remotes']",
                "remotes",
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }
    }
}
