//! Rule 6: canonical singletons and `CharacterAdded:Wait()`.

mod singletons;

use crate::nodes::Expression;

use super::super::tracker::KnownInstance;
use super::super::{CandidateMatch, MatchContext};
use super::class_matches;

#[derive(Clone, Copy)]
pub(super) enum Receiver {
    Service(&'static str),
    Class(&'static str),
    Classes(&'static [&'static str]),
}

impl Receiver {
    pub(super) fn matches(self, instance: &KnownInstance) -> bool {
        match self {
            Self::Service(service) => instance.is_service(service),
            Self::Class(class) => class_matches(instance.class(), class),
            Self::Classes(classes) => classes
                .iter()
                .copied()
                .any(|class| class_matches(instance.class(), class)),
        }
    }
}

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    singletons::match_expression(context, expression)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn suggested_name(code: &str) -> Option<String> {
        let (block, model) = analyze_luau_with_tokens(code);
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("the getter test program must analyze")
            .into_iter()
            .find(|suggestion| suggestion.current_name == "a")
            .map(|suggestion| suggestion.suggested_name)
    }

    #[test]
    fn parameterized_and_per_part_getters_fail_closed_while_tracking_propagates() {
        for code in [
            "local Players = game:GetService(\"Players\")\nlocal character: Model = nil\nlocal a = Players:GetPlayerFromCharacter(character)",
            "local Players = game:GetService(\"Players\")\nlocal a = Players:GetPlayerByUserId(userId)",
            "local MarketplaceService = game:GetService(\"MarketplaceService\")\nlocal a = MarketplaceService:GetProductInfo(id)",
            "local Players = game:GetService(\"Players\")\nlocal a = Players:GetNameFromUserIdAsync(userId)",
            "local Players = game:GetService(\"Players\")\nlocal a = Players:GetUserIdFromNameAsync(name)",
            "local player: Player = nil\nlocal a = player:GetRoleInGroup(groupId)",
            "local player: Player = nil\nlocal a = player:GetRankInGroup(groupId)",
            "local GroupService = game:GetService(\"GroupService\")\nlocal a = GroupService:GetGroupInfoAsync(groupId)",
            "local part: Part = nil\nlocal a = part:GetMass()",
            "local model: Model = nil\nlocal a = model:GetExtentsSize()",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }

        let tracked = r#"
            local Players = game:GetService("Players")
            local character: Model = nil
            local p = Players:GetPlayerFromCharacter(character)
            local a = p:GetMouse()
            return p, a
        "#;
        assert_eq!(suggested_name(tracked).as_deref(), Some("mouse"));
    }

    #[test]
    fn spatial_path_raycast_and_datastore_getters_fail_closed() {
        for code in [
            "local world: WorldModel = nil\nlocal a = world:Raycast(origin, direction, params)",
            "local a = workspace:Raycast(origin, direction, params)",
            "local a = workspace:GetPartBoundsInBox(cf, size, params)",
            "local a = workspace:GetPartBoundsInRadius(cf, radius, params)",
            "local a = workspace:GetPartsInPart(part, params)",
            "local part: Part = nil\nlocal a = part:GetTouchingParts()",
            "local part: Part = nil\nlocal a = part:GetConnectedParts()",
            "local instance: Instance = nil\nlocal a = instance:GetFullName()",
            "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetDataStore(\"Items\")",
            "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetOrderedDataStore(\"Score\")",
            "local part: Part = nil\nlocal a = part:Raycast(origin, direction, params)",
            "local character: Character = nil\nlocal a = character:GetExtentsSize()",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }

    #[test]
    fn promoted_singleton_properties_and_methods_resolve() {
        for (code, expected) in [
            (
                "local player: Player = nil\nlocal a = player.PlayerGui",
                "playerGui",
            ),
            (
                "local player: Player = nil\nlocal a = player.Backpack",
                "backpack",
            ),
            ("local a = workspace.Terrain", "terrain"),
            ("local a = workspace.Camera", "camera"),
            (
                "local character: Model = nil\nlocal a = character.HumanoidRootPart",
                "humanoidRootPart",
            ),
            (
                "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetGlobalDataStore()",
                "globalDataStore",
            ),
            (
                "local CollectionService = game:GetService(\"CollectionService\")\nlocal a = CollectionService:GetTags(inst)",
                "tags",
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal a = Players:GetPlayers()",
                "players",
            ),
            (
                "local player: Player = nil\nlocal a = player.UserId",
                "userId",
            ),
            (
                "local player: Player = nil\nlocal a = player.CharacterAdded:Wait()",
                "character",
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }
    }

    #[test]
    fn legacy_lowercase_local_player_and_bracket_getters_work() {
        let code = r#"
            local Players = game:GetService("Players")
            local a = Players.localPlayer
            local b = a.Character
            local c = b:FindFirstChildOfClass("Humanoid")
            local d = a:GetMouse()
            local e = Players['LocalPlayer']
            local f = workspace['CurrentCamera']
            return a, b, c, d, e, f
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let suggestions: std::collections::HashMap<_, _> =
            crate::rules::rename::heuristics::suggest_names(&block, &model)
                .expect("legacy localPlayer program must suggest")
                .into_iter()
                .map(|suggestion| (suggestion.current_name, suggestion.suggested_name))
                .collect();
        assert_eq!(
            suggestions.get("a").map(String::as_str),
            Some("localPlayer")
        );
        assert_eq!(suggestions.get("b").map(String::as_str), Some("character"));
        assert_eq!(suggestions.get("c").map(String::as_str), Some("humanoid"));
        assert_eq!(suggestions.get("d").map(String::as_str), Some("mouse"));
        assert_eq!(
            suggestions.get("e").map(String::as_str),
            Some("localPlayer")
        );
        assert_eq!(suggestions.get("f").map(String::as_str), Some("camera"));

        assert_eq!(
            suggested_name("local state = {}\nlocal a = state.localPlayer"),
            None,
            "plain tables must not match Players.localPlayer"
        );
    }
}
