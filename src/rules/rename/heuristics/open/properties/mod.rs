//! Open child reads on tracked Roblox container instances.
//!
//! Closed Roblox API properties, methods, events, constructors, structural
//! properties (case-insensitively), engine roots, all-caps constants, and
//! Studio default class names all fail closed so only clean user-authored
//! container children match.

mod container_children;

use crate::nodes::Expression;

use super::super::exact::catalog::{
    is_roblox_api_event, is_roblox_api_method, is_roblox_api_property,
};
use super::super::support::{direct_identifier, member_access};
use super::super::{CandidateMatch, MatchContext};
use super::is_rejected_open_name;

const CONSTRUCTOR_PROPERTIES: &[&str] = &["new", "create", "clone", "init"];

fn is_all_caps(name: &str) -> bool {
    name.chars()
        .any(|character| character.is_ascii_alphabetic())
        && !name.chars().any(|character| character.is_ascii_lowercase())
}

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let (prefix, property) = member_access(expression)?;
    let identifier = direct_identifier(prefix)?;
    let instance = context.tracker.infer_identifier(identifier)?;
    if !instance.is_any_instance() || instance.is_data_model() {
        return None;
    }
    if property.starts_with('_')
        || CONSTRUCTOR_PROPERTIES.contains(&property.as_str())
        || is_all_caps(&property)
        || is_roblox_api_property(&property)
        || is_roblox_api_method(&property)
        || is_roblox_api_event(&property)
        || is_rejected_open_name(&property)
    {
        return None;
    }
    container_children::match_member(&instance, &property)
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

    #[test]
    fn structural_aliases_api_leaks_and_non_container_fields_fail_closed() {
        for code in [
            "local a = script.parent",
            "local a = script.Parent",
            "local a = script.name",
            "local a = script.Name",
            "local a = script.className",
            "local a = script.ClassName",
            "local a = script.Icon",
            "local Lighting = game:GetService(\"Lighting\")\nlocal a = Lighting.FogEnd",
            "local ReplicatedStorage = game:GetService(\"ReplicatedStorage\")\nlocal a = ReplicatedStorage.Hit",
            "local ServerScriptService = game:GetService(\"ServerScriptService\")\nlocal a = ServerScriptService.Data",
            "local humanoid: Humanoid = nil\nlocal a = humanoid.Health",
            "local character: Model = nil\nlocal a = character.Head",
            "local a = script.Frame",
            "local a = script.new",
            "local a = script.GAME",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }
}
