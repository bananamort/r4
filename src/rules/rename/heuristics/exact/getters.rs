//! Rule 6: canonical singletons, service getters and known event waits.

use crate::nodes::{Expression, FunctionCall, Prefix};

use super::super::support::{method_call_parts, unwrap_expression};
use super::super::tracker::KnownInstance;
use super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};
use super::class_matches;

#[derive(Clone, Copy)]
enum Receiver {
    AnyInstance,
    Service(&'static str),
    Class(&'static str),
    Classes(&'static [&'static str]),
}

impl Receiver {
    fn matches(self, instance: &KnownInstance) -> bool {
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

struct PropertySpec {
    property: &'static str,
    receiver: Receiver,
    name: &'static str,
}

const PROPERTIES: &[PropertySpec] = &[
    PropertySpec {
        property: "LocalPlayer",
        receiver: Receiver::Service("Players"),
        name: "localPlayer",
    },
    PropertySpec {
        property: "localPlayer",
        receiver: Receiver::Service("Players"),
        name: "localPlayer",
    },
    PropertySpec {
        property: "Character",
        receiver: Receiver::Class("Player"),
        name: "character",
    },
    PropertySpec {
        property: "Humanoid",
        receiver: Receiver::Class("Model"),
        name: "humanoid",
    },
    PropertySpec {
        property: "CurrentCamera",
        receiver: Receiver::Classes(&["Workspace", "ViewportFrame"]),
        name: "camera",
    },
    PropertySpec {
        property: "UserId",
        receiver: Receiver::Class("Player"),
        name: "userId",
    },
];

struct MethodSpec {
    method: &'static str,
    receiver: Receiver,
    name: &'static str,
}

const METHODS: &[MethodSpec] = &[
    MethodSpec {
        method: "GetMouse",
        receiver: Receiver::Class("Player"),
        name: "mouse",
    },
    MethodSpec {
        method: "GetPlayerFromCharacter",
        receiver: Receiver::Service("Players"),
        name: "player",
    },
    MethodSpec {
        method: "GetPlayerByUserId",
        receiver: Receiver::Service("Players"),
        name: "player",
    },
    MethodSpec {
        method: "GetUserIdFromNameAsync",
        receiver: Receiver::Service("Players"),
        name: "userId",
    },
    MethodSpec {
        method: "GetNameFromUserIdAsync",
        receiver: Receiver::Service("Players"),
        name: "userName",
    },
    MethodSpec {
        method: "GetRankInGroup",
        receiver: Receiver::Class("Player"),
        name: "rank",
    },
    MethodSpec {
        method: "GetRoleInGroup",
        receiver: Receiver::Class("Player"),
        name: "role",
    },
    MethodSpec {
        method: "GetGroupInfoAsync",
        receiver: Receiver::Service("GroupService"),
        name: "groupInfo",
    },
    MethodSpec {
        method: "GetDataStore",
        receiver: Receiver::Service("DataStoreService"),
        name: "dataStore",
    },
    MethodSpec {
        method: "GetOrderedDataStore",
        receiver: Receiver::Service("DataStoreService"),
        name: "orderedDataStore",
    },
    MethodSpec {
        method: "GetGlobalDataStore",
        receiver: Receiver::Service("DataStoreService"),
        name: "globalDataStore",
    },
    MethodSpec {
        method: "GetProductInfo",
        receiver: Receiver::Service("MarketplaceService"),
        name: "productInfo",
    },
    MethodSpec {
        method: "GetFullName",
        receiver: Receiver::AnyInstance,
        name: "fullName",
    },
    MethodSpec {
        method: "GetExtentsSize",
        receiver: Receiver::Class("Model"),
        name: "extentsSize",
    },
    MethodSpec {
        method: "GetMass",
        receiver: Receiver::Class("BasePart"),
        name: "mass",
    },
    MethodSpec {
        method: "GetConnectedParts",
        receiver: Receiver::Class("BasePart"),
        name: "connectedParts",
    },
    MethodSpec {
        method: "GetTouchingParts",
        receiver: Receiver::Class("BasePart"),
        name: "touchingParts",
    },
    MethodSpec {
        method: "GetPartBoundsInBox",
        receiver: Receiver::Classes(&["Workspace", "WorldModel"]),
        name: "partsInBox",
    },
    MethodSpec {
        method: "GetPartBoundsInRadius",
        receiver: Receiver::Classes(&["Workspace", "WorldModel"]),
        name: "partsInRadius",
    },
    MethodSpec {
        method: "GetPartsInPart",
        receiver: Receiver::Classes(&["Workspace", "WorldModel"]),
        name: "partsInPart",
    },
    MethodSpec {
        method: "Raycast",
        receiver: Receiver::Classes(&["Workspace", "WorldModel"]),
        name: "raycastResult",
    },
    MethodSpec {
        method: "GetTags",
        receiver: Receiver::Service("CollectionService"),
        name: "tags",
    },
    MethodSpec {
        method: "GetPlayers",
        receiver: Receiver::Service("Players"),
        name: "players",
    },
];

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    match unwrap_expression(expression) {
        Expression::Field(field) => {
            let receiver = context.tracker.infer_prefix(field.get_prefix())?;
            let property = field.get_field().get_name().as_str();
            PROPERTIES.iter().find_map(|spec| {
                if spec.property == property && spec.receiver.matches(&receiver) {
                    Some(plain(
                        spec.name.to_owned(),
                        CandidateOrigin::Exact,
                        NameKind::Default,
                    ))
                } else {
                    None
                }
            })
        }
        Expression::Call(call) => match_method(context, call),
        _ => None,
    }
}

fn match_method(context: &MatchContext<'_, '_>, call: &FunctionCall) -> Option<CandidateMatch> {
    let (method, prefix) = method_call_parts(call)?;
    if method.get_name() == "Wait" {
        return match_character_added_wait(context, prefix);
    }

    let receiver = context.tracker.infer_prefix(prefix)?;
    METHODS.iter().find_map(|spec| {
        if spec.method == method.get_name().as_str() && spec.receiver.matches(&receiver) {
            Some(plain(
                spec.name.to_owned(),
                CandidateOrigin::Exact,
                NameKind::Default,
            ))
        } else {
            None
        }
    })
}

fn match_character_added_wait(
    context: &MatchContext<'_, '_>,
    prefix: &Prefix,
) -> Option<CandidateMatch> {
    let Prefix::Field(event) = prefix else {
        return None;
    };
    if event.get_field().get_name() != "CharacterAdded" {
        return None;
    }
    context
        .tracker
        .infer_prefix(event.get_prefix())
        .filter(|receiver| receiver.is_class("Player"))?;
    Some(plain(
        "character".to_owned(),
        CandidateOrigin::Exact,
        NameKind::Default,
    ))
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
    fn legacy_lowercase_local_player_matches_players_service_only() {
        let code = r#"
            local Players = game:GetService("Players")
            local a = Players.localPlayer
            local b = a.Character
            local c = b:FindFirstChildOfClass("Humanoid")
            local d = a:GetMouse()
            return a, b, c, d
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
            suggested_name("local state = {}\nlocal a = state.localPlayer"),
            None,
            "plain tables must not match Players.localPlayer"
        );
    }
}
