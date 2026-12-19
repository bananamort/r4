//! Rules 2 & 4: open-string attribute lookups, actor (`Player`) child lookups,
//! and general container child/ancestor lookups.

mod actor_children;
mod attributes;
mod container_children;

use crate::nodes::Expression;

use super::super::{CandidateMatch, MatchContext};

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    attributes::match_expression(context, expression)
        .or_else(|| actor_children::match_expression(context, expression))
        .or_else(|| container_children::match_expression(context, expression))
}

#[cfg(test)]
mod test {
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn suggested_name(code: &str) -> Option<String> {
        let (block, model) = analyze_luau_with_tokens(code);
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("the lookup test program must analyze")
            .into_iter()
            .find(|suggestion| suggestion.current_name == "a")
            .map(|suggestion| suggestion.suggested_name)
    }

    #[test]
    fn child_and_attribute_keys_stay_open_strings() {
        assert_eq!(
            suggested_name(
                "local model: Model = nil\nlocal a = model:FindFirstChild(\"MaxHealth\")"
            )
            .as_deref(),
            Some("maxHealth")
        );
        assert_eq!(
            suggested_name("local model: Model = nil\nlocal a = model:WaitForChild(\"tmp\")"),
            None,
            "abbreviations must fail closed"
        );
        assert_eq!(
            suggested_name("local char: Model = nil\nlocal a = char:GetAttribute(\"ID\")")
                .as_deref(),
            Some("id")
        );
    }

    #[test]
    fn actor_and_container_lookups_disambiguate_values_without_doubling_player_prefix() {
        let code = r#"
            local ReplicatedStorage = game:GetService("ReplicatedStorage")
            local localPlayer = game:GetService("Players").LocalPlayer
            local a = ReplicatedStorage:WaitForChild("Values")
            local b = localPlayer:WaitForChild("Values")
            local c = localPlayer:WaitForChild("PlayerGui")
            local d = localPlayer:FindFirstChildOfClass("PlayerGui") or localPlayer:WaitForChild("PlayerGui", 600)
            return a, b, c, d
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let suggestions: std::collections::HashMap<_, _> =
            crate::rules::rename::heuristics::suggest_names(&block, &model)
                .expect("actor vs container lookup program must suggest")
                .into_iter()
                .map(|suggestion| (suggestion.current_name, suggestion.suggested_name))
                .collect();
        assert_eq!(suggestions.get("a").map(String::as_str), Some("values"));
        assert_eq!(
            suggestions.get("b").map(String::as_str),
            Some("playerValues")
        );
        assert_eq!(suggestions.get("c").map(String::as_str), Some("playerGui"));
        assert_eq!(suggestions.get("d").map(String::as_str), Some("playerGui"));
    }

    #[test]
    fn chained_ancestor_default_class_and_reserved_lookups_fail_closed() {
        for code in [
            "local a = script:FindFirstAncestor(\"Root\")",
            "local a = script.Parent:WaitForChild(\"Right Leg\"):WaitForChild(\"Health\")",
            "local a = (script:WaitForChild(\"Menu\")):WaitForChild(\"Title\")",
            "local a = script:FindFirstChildOfClass(\"Humanoid\"):WaitForChild(\"Animator\")",
            "local ReplicatedStorage = game:GetService(\"ReplicatedStorage\")\nlocal a = ReplicatedStorage:WaitForChild(\"Game\")",
            "local a = game:WaitForChild(\"Workspace\")",
            "local a = script:WaitForChild(\"Name\")",
            "local a = script:WaitForChild(\"TextButton\")",
            "local a = script:WaitForChild(\"Frame\")",
            "local a = script:WaitForChild(\"Load\")",
            "local a = script:GetAttribute(\"Parent\")",
            "local a = script:GetAttribute(\"Frame\")",
            "local player: Player = nil\nlocal a = player:WaitForChild(\"Frame\")",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }
}
