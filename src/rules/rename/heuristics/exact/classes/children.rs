//! Child engine class lookups (`FindFirstChildOfClass`,
//! `FindFirstChildWhichIsA`), qualifying on clean non-generic receivers,
//! emitting bare class names on proven base receivers, and failing closed on
//! unresolved receivers.

use crate::nodes::{Expression, Prefix};

use super::super::super::support::{
    direct_identifier, first_string_argument, method_call_parts, prefix_member_access,
    unwrap_expression,
};
use super::super::super::tracker::KnownInstance;
use super::super::super::{
    CandidateMatch, CandidateOrigin, MatchContext, QualifiedMatch, Qualifier,
    GENERIC_ENTITY_QUALIFIERS,
};
use super::super::catalog::is_roblox_class;

const CHILD_CLASS_METHODS: &[&str] = &["FindFirstChildOfClass", "FindFirstChildWhichIsA"];

const CLASS_BASE_QUALIFIERS: &[&str] = &[
    "char",
    "character",
    "chat",
    "lighting",
    "localplayer",
    "model",
    "parent",
    "part",
    "player",
    "players",
    "replicatedfirst",
    "replicatedstorage",
    "root",
    "script",
    "serverscriptservice",
    "serverstorage",
    "soundservice",
    "startergui",
    "starterpack",
    "starterplayer",
    "terrain",
    "textchatservice",
    "workspace",
];

pub(super) const REJECTED_CHILD_CLASSES: &[&str] = &[
    "BasePart",
    "BillboardGui",
    "BoolValue",
    "BrickColorValue",
    "CFrameValue",
    "Color3Value",
    "Configuration",
    "Folder",
    "Frame",
    "ImageButton",
    "ImageLabel",
    "Instance",
    "IntValue",
    "LocalScript",
    "MeshPart",
    "Model",
    "ModuleScript",
    "NumberValue",
    "ObjectValue",
    "Part",
    "RayValue",
    "ScreenGui",
    "Script",
    "ScrollingFrame",
    "StringValue",
    "SurfaceGui",
    "TextButton",
    "TextLabel",
    "ValueBase",
    "Vector3Value",
];

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    let receiver = context.tracker.infer_prefix(prefix)?;
    if !receiver.is_any_instance() {
        return None;
    }
    if !CHILD_CLASS_METHODS.contains(&method.get_name().as_str()) {
        return None;
    }
    let class = first_string_argument(call)?;
    if !is_roblox_class(&class)
        || REJECTED_CHILD_CLASSES
            .binary_search(&class.as_str())
            .is_ok()
    {
        return None;
    }

    let qualifier = extract_receiver_qualifier(context, prefix, &receiver)?;
    Some(CandidateMatch::Qualified(QualifiedMatch {
        qualifier,
        base: class,
        origin: CandidateOrigin::Exact,
        bare_qualifiers: CLASS_BASE_QUALIFIERS,
        rejected_qualifiers: GENERIC_ENTITY_QUALIFIERS,
    }))
}

fn extract_receiver_qualifier(
    context: &MatchContext<'_, '_>,
    prefix: &Prefix,
    receiver: &KnownInstance,
) -> Option<Qualifier> {
    if let Some(identifier) = direct_identifier(prefix) {
        if let Some(canonical) = canonical_base_receiver(receiver) {
            let name = identifier.get_name();
            if CLASS_BASE_QUALIFIERS.contains(&name.to_ascii_lowercase().as_str())
                || is_stripped_placeholder(name)
            {
                return Some(Qualifier::ExactText(canonical));
            }
        }
        return Some(match context.model.resolve_identifier(identifier) {
            Some(symbol) => Qualifier::Symbol(symbol),
            None => Qualifier::Text(identifier.get_name().clone()),
        });
    }

    let (inner, member) = prefix_member_access(prefix)?;
    if matches!(member.as_str(), "LocalPlayer" | "localPlayer")
        && context
            .tracker
            .infer_prefix(inner)
            .is_some_and(|instance| instance.is_service("Players"))
    {
        return Some(Qualifier::ExactText("localPlayer"));
    }
    if matches!(member.as_str(), "Workspace" | "workspace")
        && context
            .tracker
            .infer_prefix(inner)
            .is_some_and(|instance| instance.is_data_model())
    {
        return Some(Qualifier::ExactText("workspace"));
    }
    if !matches!(member.as_str(), "Character" | "Parent") {
        return None;
    }

    let identifier = direct_identifier(inner)?;
    Some(match context.model.resolve_identifier(identifier) {
        Some(symbol) => Qualifier::Symbol(symbol),
        None => Qualifier::Text(identifier.get_name().clone()),
    })
}

fn is_stripped_placeholder(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() <= 2
        || (bytes.len() >= 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1..].iter().all(u8::is_ascii_digit))
}

fn canonical_base_receiver(instance: &KnownInstance) -> Option<&'static str> {
    if let Some(service) = instance.service() {
        let name = match service {
            "Chat" => "chat",
            "Lighting" => "lighting",
            "Players" => "players",
            "ReplicatedFirst" => "replicatedFirst",
            "ReplicatedStorage" => "replicatedStorage",
            "ServerScriptService" => "serverScriptService",
            "ServerStorage" => "serverStorage",
            "SoundService" => "soundService",
            "StarterGui" => "starterGui",
            "StarterPack" => "starterPack",
            "StarterPlayer" => "starterPlayer",
            "TextChatService" => "textChatService",
            "Workspace" => "workspace",
            _ => return None,
        };
        return Some(name);
    }
    match instance.class()? {
        "Workspace" => Some("workspace"),
        "Player" => Some("player"),
        "Terrain" => Some("terrain"),
        "Script" | "LocalScript" | "ModuleScript" => Some("script"),
        _ => None,
    }
}
