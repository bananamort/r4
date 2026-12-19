//! Singleton property reads, singleton method getters, and `CharacterAdded:Wait()`.

use crate::nodes::{Expression, FunctionCall, Prefix};

use super::super::super::support::{
    member_access, method_call_parts, prefix_member_access, unwrap_expression,
};
use super::super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};
use super::Receiver;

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

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let expression = unwrap_expression(expression);
    if let Expression::Call(call) = expression {
        return match_method(context, call);
    }

    let (prefix, property) = member_access(expression)?;
    let receiver = context.tracker.infer_prefix(prefix)?;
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
    let (base, event_name) = prefix_member_access(prefix)?;
    if event_name != "CharacterAdded" {
        return None;
    }
    context
        .tracker
        .infer_prefix(base)
        .filter(|receiver| receiver.is_class("Player"))?;
    Some(plain(
        "character".to_owned(),
        CandidateOrigin::Exact,
        NameKind::Default,
    ))
}
