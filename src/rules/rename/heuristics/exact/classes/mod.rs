//! Rule 3: closed engine class lookups (`*OfClass` / `*WhichIsA`), split into
//! ancestor lookups and closed `(Receiver, SingletonClass)` child lookups.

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
    fn closed_singleton_child_and_ancestor_class_lookups_match() {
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

        for (code, expected) in [
            (
                "local a = script:FindFirstAncestorOfClass(\"Plugin\")",
                "plugin",
            ),
            (
                "local a = script:FindFirstAncestorWhichIsA(\"Plugin\")",
                "plugin",
            ),
            (
                "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Humanoid\")",
                "humanoid",
            ),
            (
                "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Animator\")",
                "animator",
            ),
            (
                "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Shirt\")",
                "shirt",
            ),
            (
                "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Pants\")",
                "pants",
            ),
            (
                "local humanoid: Humanoid = nil\nlocal a = humanoid:FindFirstChildOfClass(\"Animator\")",
                "animator",
            ),
            (
                "local character: Model = nil\nlocal a = character:FindFirstChildOfClass(\"Humanoid\"):FindFirstChildOfClass(\"Animator\")",
                "animator",
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal a = Players.LocalPlayer:FindFirstChildOfClass(\"PlayerGui\")",
                "playerGui",
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal a = Players.LocalPlayer:FindFirstChildOfClass(\"Backpack\")",
                "backpack",
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal a = Players:FindFirstChildWhichIsA(\"Player\")",
                "player",
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal v0 = Players.LocalPlayer\nlocal a = v0.Character:FindFirstChildOfClass(\"Humanoid\")",
                "humanoid",
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal v0 = Players.LocalPlayer\nlocal a = v0:FindFirstChildOfClass(\"PlayerGui\") or v0:FindFirstChildWhichIsA(\"PlayerGui\")",
                "playerGui",
            ),
            (
                "local Workspace = game:GetService(\"Workspace\")\nlocal a = Workspace:FindFirstChildOfClass(\"Terrain\")",
                "terrain",
            ),
            (
                "local a = workspace:FindFirstChildOfClass(\"Camera\")",
                "camera",
            ),
            (
                "local a = workspace.Terrain:FindFirstChildOfClass(\"Clouds\")",
                "clouds",
            ),
            (
                "local a = game.Lighting:FindFirstChildOfClass(\"Atmosphere\")",
                "atmosphere",
            ),
            (
                "local Lighting = game:GetService(\"Lighting\")\nlocal a = Lighting:FindFirstChildOfClass(\"Sky\")",
                "sky",
            ),
            (
                "local Lighting = game:GetService(\"Lighting\")\nlocal a = Lighting:FindFirstChildOfClass(\"Clouds\")",
                "clouds",
            ),
            (
                "local Lighting = game:GetService(\"Lighting\")\nlocal a = Lighting:FindFirstChildOfClass(\"BloomEffect\")",
                "bloomEffect",
            ),
            (
                "local Lighting = game:GetService(\"Lighting\")\nlocal a = Lighting:FindFirstChildOfClass(\"BlurEffect\")",
                "blurEffect",
            ),
            (
                "local Lighting = game:GetService(\"Lighting\")\nlocal a = Lighting:FindFirstChildOfClass(\"ColorCorrectionEffect\")",
                "colorCorrectionEffect",
            ),
            (
                "local Lighting = game:GetService(\"Lighting\")\nlocal a = Lighting:FindFirstChildOfClass(\"DepthOfFieldEffect\")",
                "depthOfFieldEffect",
            ),
            (
                "local Lighting = game:GetService(\"Lighting\")\nlocal a = Lighting:FindFirstChildOfClass(\"SunRaysEffect\")",
                "sunRaysEffect",
            ),
            (
                "local StarterPlayer = game:GetService(\"StarterPlayer\")\nlocal a = StarterPlayer:FindFirstChildOfClass(\"StarterPlayerScripts\")",
                "starterPlayerScripts",
            ),
            (
                "local StarterPlayer = game:GetService(\"StarterPlayer\")\nlocal a = StarterPlayer:FindFirstChildOfClass(\"StarterCharacterScripts\")",
                "starterCharacterScripts",
            ),
            (
                "local TextChatService = game:GetService(\"TextChatService\")\nlocal a = TextChatService:FindFirstChildOfClass(\"ChatInputBarConfiguration\")",
                "chatInputBarConfiguration",
            ),
            (
                "local TextChatService = game:GetService(\"TextChatService\")\nlocal a = TextChatService:FindFirstChildOfClass(\"ChatWindowConfiguration\")",
                "chatWindowConfiguration",
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }
    }

    #[test]
    fn non_singleton_and_unproven_receiver_class_lookups_fail_closed() {
        for code in [
            "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"FakeClass\")",
            "local model: Model = nil\nlocal a = model:FindFirstChildWhichIsA(\"humanoid\")",
            "local model: Model = nil\nlocal a = model:FindFirstChildWhichIsA(\"BasePart\")",
            "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Tool\")",
            "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Attachment\")",
            "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Sky\")",
            "local part: Part = nil\nlocal a = part:FindFirstAncestorWhichIsA(\"Model\")",
            "local a = script:FindFirstAncestorOfClass(\"Folder\")",
            "local a = script:FindFirstAncestorWhichIsA(\"ModuleScript\")",
            "local a = script:FindFirstAncestorWhichIsA(\"Script\")",
            "local a = script:FindFirstAncestorOfClass(\"ScreenGui\")",
            "local a = script:FindFirstChildOfClass(\"ModuleScript\")",
            "local a = script:FindFirstChildWhichIsA(\"Configuration\")",
            "local a = script.Parent:FindFirstChildOfClass(\"Tool\")",
            "local hit: BasePart = nil\nlocal a = hit.Parent:FindFirstChildWhichIsA(\"Humanoid\")",
            "local mainTarget: Instance = nil\nlocal a = mainTarget:FindFirstChildWhichIsA(\"Humanoid\")",
            "local x: Instance = nil\nlocal a = x:FindFirstChildWhichIsA(\"Humanoid\")",
            "local sp: Instance = nil\nlocal a = sp.Parent:FindFirstChildOfClass(\"Humanoid\")",
            "local foo: Instance = nil\nlocal a = foo.bar:FindFirstChildOfClass(\"Humanoid\")",
            "local Chat = game:GetService(\"Chat\")\nlocal a = Chat:FindFirstChildOfClass(\"Atmosphere\")",
            "local ReplicatedStorage = game:GetService(\"ReplicatedStorage\")\nlocal a = ReplicatedStorage:FindFirstChildOfClass(\"Tool\")",
            "local a = game.Workspace:FindFirstChildOfClass(\"BillboardGui\")",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }
}
