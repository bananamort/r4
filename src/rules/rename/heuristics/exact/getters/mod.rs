//! Rule 6: canonical singletons, argument-aware service getters, and known
//! event waits.

mod argument_aware;
mod singletons;

use crate::nodes::Expression;

use super::super::tracker::KnownInstance;
use super::super::{CandidateMatch, MatchContext};
use super::class_matches;

#[derive(Clone, Copy)]
pub(super) enum Receiver {
    AnyInstance,
    Service(&'static str),
    Class(&'static str),
    Classes(&'static [&'static str]),
}

impl Receiver {
    pub(super) fn matches(self, instance: &KnownInstance) -> bool {
        match self {
            Self::AnyInstance => instance.is_any_instance(),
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
        .or_else(|| argument_aware::match_expression(context, expression))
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
    fn expanded_basepart_classes_use_part_getters() {
        for class in [
            "Seat",
            "VehicleSeat",
            "SpawnLocation",
            "WedgePart",
            "CornerWedgePart",
            "TrussPart",
            "PartOperation",
            "NegateOperation",
            "IntersectOperation",
            "Terrain",
            "Part",
            "MeshPart",
            "UnionOperation",
            "TriangleMeshPart",
            "FormFactorPart",
        ] {
            let code = format!("local obj: {class} = nil\nlocal a = obj:GetMass()");
            assert_eq!(
                suggested_name(&code).as_deref(),
                Some("mass"),
                "`{class}` must be a BasePart"
            );
        }
        assert!(class_matches(Some("TriangleMeshPart"), "BasePart"));
        assert!(class_matches(Some("FormFactorPart"), "BasePart"));
        assert!(!class_matches(Some("Character"), "Model"));
    }

    #[test]
    fn workspace_and_world_model_share_physics_getters() {
        for (method, args, expected) in [
            ("Raycast", "origin, direction, params", "raycastResult"),
            ("GetPartBoundsInBox", "cf, size, params", "partsInBox"),
            (
                "GetPartBoundsInRadius",
                "cf, radius, params",
                "partsInRadius",
            ),
            ("GetPartsInPart", "part, params", "partsInPart"),
        ] {
            let code = format!("local world: WorldModel = nil\nlocal a = world:{method}({args})");
            assert_eq!(
                suggested_name(&code).as_deref(),
                Some(expected),
                "WorldModel:{method}"
            );
        }

        for code in [
            "local part: Part = nil\nlocal a = part:Raycast(origin, direction, params)",
            "local character: Character = nil\nlocal a = character:GetExtentsSize()",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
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

    #[test]
    fn argument_aware_getters_qualify_clean_arguments_and_fail_closed_on_unresolved() {
        for (code, expected) in [
            (
                "local Players = game:GetService(\"Players\")\nlocal character: Model = nil\nlocal a = Players:GetPlayerFromCharacter(character)",
                Some("player"),
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal hit: Part = nil\nlocal a = Players:GetPlayerFromCharacter(hit.Parent)",
                Some("hitPlayer"),
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal enemy: Player = nil\nlocal a = Players:GetPlayerFromCharacter(enemy.Character)",
                Some("enemyPlayer"),
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal a = Players:GetPlayerFromCharacter(target.Parent)",
                Some("targetPlayer"),
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal foo = {}\nlocal a = Players:GetPlayerFromCharacter(foo.bar)",
                None,
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal sp = {}\nlocal a = Players:GetPlayerFromCharacter(sp.Parent)",
                None,
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal a = Players:GetPlayerFromCharacter(script.Parent)",
                None,
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal v10 = {}\nlocal a = Players:GetPlayerFromCharacter(v10.Parent)",
                None,
            ),
            (
                "local Players = game:GetService(\"Players\")\nlocal child = {}\nlocal a = Players:GetPlayerFromCharacter(child.Part1.Parent)",
                None,
            ),
            (
                "local a = workspace:Raycast(origin, dir, params)",
                Some("raycastResult"),
            ),
            (
                "local a = workspace:Raycast(ray.Origin, ray.Direction, params)",
                Some("raycastResult"),
            ),
            (
                "local screenRay = {}\nlocal a = workspace:Raycast(screenRay.Origin, dir, params)",
                Some("screenRayRaycastResult"),
            ),
            (
                "local leftTarget: Part = nil\nlocal a = workspace:Raycast(leftTarget.Position, dir, params)",
                Some("leftTargetRaycastResult"),
            ),
            (
                "local l = {}\nlocal a = workspace:Raycast(l.Position, dir, params)",
                None,
            ),
            (
                "local part: Part = nil\nlocal a = workspace:Raycast(part.Position, dir, params)",
                None,
            ),
            (
                "local a = workspace:Raycast(origin + direction, dir, params)",
                None,
            ),
            (
                "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetDataStore(\"Items\")",
                Some("itemsDataStore"),
            ),
            (
                "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetDataStore(\"PlayerData\")",
                Some("playerDataStore"),
            ),
            (
                "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetDataStore(\"Player\")",
                Some("playerDataStore"),
            ),
            (
                "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetOrderedDataStore(\"Score\")",
                Some("scoreOrderedDataStore"),
            ),
            (
                "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetDataStore(\"_package/eryn.io/Cmdr\")",
                None,
            ),
            (
                "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetOrderedDataStore(\"LB\")",
                None,
            ),
            (
                "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetDataStore(keyName)",
                None,
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), expected, "`{code}`");
        }
    }
}
