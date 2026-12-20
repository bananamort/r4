//! Rule 3: closed engine class lookups (`*OfClass` / `*WhichIsA`), split into
//! ancestor lookups and receiver-aware child lookups.

mod ancestors;
mod children;

use crate::nodes::Expression;

use super::super::{CandidateMatch, MatchContext};

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    ancestors::match_expression(context, expression)
        .or_else(|| children::match_expression(context, expression))
}

#[cfg(test)]
mod test {
    use super::super::catalog::is_roblox_class;
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn suggested_name(code: &str) -> Option<String> {
        let (block, model) = analyze_luau_with_tokens(code);
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("the class test program must analyze")
            .into_iter()
            .find(|suggestion| suggestion.current_name == "a")
            .map(|suggestion| suggestion.suggested_name)
    }

    #[test]
    fn class_catalog_is_closed_and_real_classes_are_exact() {
        for class in [
            "Humanoid",
            "Model",
            "Part",
            "BasePart",
            "Folder",
            "ScreenGui",
            "TextLabel",
            "RemoteEvent",
            "ProximityPrompt",
            "UIGradient",
        ] {
            assert!(is_roblox_class(class), "`{class}` must be a class");
        }
        for class in ["FakeClass", "NexusContainer", "Human", "Ancestor"] {
            assert!(!is_roblox_class(class), "`{class}` must not be a class");
        }

        assert!(super::children::REJECTED_CHILD_CLASSES
            .windows(2)
            .all(|pair| pair[0] < pair[1]));

        for (code, expected) in [
            (
                "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Humanoid\")",
                "humanoid",
            ),
            (
                "local a = script:FindFirstAncestorOfClass(\"Plugin\")",
                "plugin",
            ),
            (
                "local a = script:FindFirstAncestorWhichIsA(\"Plugin\")",
                "plugin",
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }
        for code in [
            "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"FakeClass\")",
            "local model: Model = nil\nlocal a = model:FindFirstChildWhichIsA(\"humanoid\")",
            "local part: Part = nil\nlocal a = part:FindFirstAncestorWhichIsA(\"Model\")",
            "local a = script:FindFirstAncestorOfClass(\"Folder\")",
            "local a = script:FindFirstAncestorWhichIsA(\"ModuleScript\")",
            "local a = script:FindFirstAncestorWhichIsA(\"Script\")",
            "local a = script:FindFirstAncestorOfClass(\"ScreenGui\")",
            "local model: Model = nil\nlocal a = model:FindFirstChildWhichIsA(\"BasePart\")",
            "local a = script:FindFirstChildOfClass(\"ModuleScript\")",
            "local a = script:FindFirstChildWhichIsA(\"Configuration\")",
            "local a = game.Workspace:FindFirstChildOfClass(\"BillboardGui\")",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }

    #[test]
    fn child_class_lookups_qualify_distinct_receivers_and_strip_container_prefixes() {
        let code = r#"
            local mainTarget: Instance = nil
            local otherTarget: Instance = nil
            local a = mainTarget:FindFirstChildWhichIsA("Humanoid")
            local b = otherTarget:FindFirstChildWhichIsA("Humanoid")
            return a, b
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let suggestions: std::collections::HashMap<_, _> =
            crate::rules::rename::heuristics::suggest_names(&block, &model)
                .expect("receiver-qualified class lookups must suggest")
                .into_iter()
                .map(|suggestion| (suggestion.current_name, suggestion.suggested_name))
                .collect();
        assert_eq!(
            suggestions.get("a").map(String::as_str),
            Some("mainTargetHumanoid")
        );
        assert_eq!(
            suggestions.get("b").map(String::as_str),
            Some("otherTargetHumanoid")
        );

        for (case, expected) in [
            (
                "local x: Instance = nil\nlocal a = x:FindFirstChildWhichIsA(\"Humanoid\")",
                None,
            ),
            (
                "local sp: Instance = nil\nlocal a = sp.Parent:FindFirstChildOfClass(\"Humanoid\")",
                None,
            ),
            (
                "local foo: Instance = nil\nlocal a = foo.bar:FindFirstChildOfClass(\"Humanoid\")",
                None,
            ),
            (
                "local a = script.Parent:FindFirstChildOfClass(\"Tool\")",
                Some("tool"),
            ),
            (
                "local Lighting = game:GetService(\"Lighting\")\nlocal a = Lighting:FindFirstChildOfClass(\"Atmosphere\")",
                Some("atmosphere"),
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal a = Players:FindFirstChildWhichIsA(\"Player\")",
                Some("player"),
            ),
            (
                "local TextChatService = game:GetService(\"TextChatService\")\nlocal a = TextChatService:FindFirstChildOfClass(\"ChatInputBarConfiguration\")",
                Some("chatInputBarConfiguration"),
            ),
            (
                "local v0 = game:GetService(\"StarterPlayer\")\nlocal a = v0:FindFirstChildOfClass(\"StarterPlayerScripts\")",
                Some("starterPlayerScripts"),
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal a = Players.LocalPlayer:FindFirstChildOfClass(\"PlayerGui\")",
                Some("playerGui"),
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal v0 = Players.LocalPlayer\nlocal a = v0.Character:FindFirstChildOfClass(\"Humanoid\")",
                Some("humanoid"),
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal v0 = Players.LocalPlayer\nlocal a = v0:FindFirstChildOfClass(\"PlayerGui\") or v0:WaitForChild(\"PlayerGui\", 600)",
                Some("playerGui"),
            ),
            (
                "local enemy: Player = nil\nlocal a = enemy.Character:FindFirstChildOfClass(\"Humanoid\")",
                Some("enemyHumanoid"),
            ),
            (
                "local faiwtlwexu: Player = nil\nlocal a = faiwtlwexu.Character:FindFirstChildOfClass(\"Humanoid\")",
                None,
            ),
            (
                "local hit: BasePart = nil\nlocal a = hit.Parent:FindFirstChildWhichIsA(\"Humanoid\")",
                Some("hitHumanoid"),
            ),
            (
                "local Chat = game:GetService(\"Chat\")\nlocal a = Chat:FindFirstChildOfClass(\"Atmosphere\")",
                Some("atmosphere"),
            ),
            (
                "local ReplicatedFirst = game:GetService(\"ReplicatedFirst\")\nlocal a = ReplicatedFirst:FindFirstChildOfClass(\"Tool\")",
                Some("tool"),
            ),
            (
                "local ReplicatedStorage = game:GetService(\"ReplicatedStorage\")\nlocal a = ReplicatedStorage:FindFirstChildOfClass(\"Tool\")",
                Some("tool"),
            ),
            (
                "local ServerScriptService = game:GetService(\"ServerScriptService\")\nlocal a = ServerScriptService:FindFirstChildOfClass(\"Tool\")",
                Some("tool"),
            ),
            (
                "local ServerStorage = game:GetService(\"ServerStorage\")\nlocal a = ServerStorage:FindFirstChildOfClass(\"Tool\")",
                Some("tool"),
            ),
            (
                "local SoundService = game:GetService(\"SoundService\")\nlocal a = SoundService:FindFirstChildOfClass(\"Tool\")",
                Some("tool"),
            ),
            (
                "local StarterGui = game:GetService(\"StarterGui\")\nlocal a = StarterGui:FindFirstChildOfClass(\"Tool\")",
                Some("tool"),
            ),
            (
                "local StarterPack = game:GetService(\"StarterPack\")\nlocal a = StarterPack:FindFirstChildOfClass(\"Tool\")",
                Some("tool"),
            ),
            (
                "local Workspace = game:GetService(\"Workspace\")\nlocal a = Workspace:FindFirstChildOfClass(\"Terrain\")",
                Some("terrain"),
            ),
            (
                "local terrain = workspace.Terrain\nlocal a = terrain:FindFirstChildOfClass(\"Clouds\")",
                Some("clouds"),
            ),
            (
                "local v0 = workspace.Terrain\nlocal a = v0:FindFirstChildOfClass(\"Clouds\")",
                Some("clouds"),
            ),
        ] {
            assert_eq!(suggested_name(case).as_deref(), expected, "`{case}`");
        }
    }
}
