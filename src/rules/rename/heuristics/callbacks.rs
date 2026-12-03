//! Rule 9: fixed-signature event and callback parameters.

use crate::nodes::{
    AssignStatement, Expression, FunctionCall, FunctionExpression, Identifier, Prefix,
    TypedIdentifier, Variable,
};

use super::support::{method_call_parts, unwrap_expression};
use super::tracker::KnownInstance;
use super::{MatchContext, NameKind};

#[derive(Clone, Copy)]
enum Arity {
    Exact(usize),
    AtLeast(usize),
}

impl Arity {
    fn matches(self, count: usize) -> bool {
        match self {
            Self::Exact(expected) => count == expected,
            Self::AtLeast(minimum) => count >= minimum,
        }
    }
}

#[derive(Clone, Copy)]
enum ReceiverRule {
    AnyInstance,
    Service(&'static str),
    Class(&'static str),
    Classes(&'static [&'static str]),
}

impl ReceiverRule {
    fn matches(self, context: &MatchContext<'_, '_>, base: Option<&Prefix>) -> bool {
        let Some(base) = base else {
            return false;
        };
        let Some(instance) = context.tracker.infer_prefix(base) else {
            return false;
        };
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

fn class_matches(actual: Option<&str>, expected: &str) -> bool {
    let Some(actual) = actual else {
        return false;
    };
    actual == expected
        || (expected == "BasePart" && matches!(actual, "Part" | "MeshPart" | "UnionOperation"))
        || (expected == "Model" && actual == "Character")
}

struct EventSpec {
    event: &'static str,
    arity: Arity,
    receiver: ReceiverRule,
    names: &'static [&'static str],
}

const EVENTS: &[EventSpec] = &[
    EventSpec {
        event: "PlayerAdded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("Players"),
        names: &["player"],
    },
    EventSpec {
        event: "PlayerRemoving",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("Players"),
        names: &["player"],
    },
    EventSpec {
        event: "CharacterAdded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &["character"],
    },
    EventSpec {
        event: "CharacterRemoving",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &["character"],
    },
    EventSpec {
        event: "CharacterAppearanceLoaded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &["character"],
    },
    EventSpec {
        event: "Heartbeat",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["deltaTime"],
    },
    EventSpec {
        event: "RenderStepped",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["deltaTime"],
    },
    EventSpec {
        event: "PreSimulation",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["deltaTime"],
    },
    EventSpec {
        event: "PostSimulation",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["deltaTime"],
    },
    EventSpec {
        event: "PreRender",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["deltaTime"],
    },
    EventSpec {
        event: "Stepped",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["time"],
    },
    EventSpec {
        event: "Stepped",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("RunService"),
        names: &["time", "deltaTime"],
    },
    EventSpec {
        event: "InputBegan",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input"],
    },
    EventSpec {
        event: "InputBegan",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        event: "InputEnded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input"],
    },
    EventSpec {
        event: "InputEnded",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        event: "InputChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input"],
    },
    EventSpec {
        event: "InputChanged",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        event: "TouchEnded",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        event: "TouchStarted",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        event: "TouchMoved",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        event: "TouchTap",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        event: "LastInputTypeChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["lastInputType"],
    },
    EventSpec {
        event: "Touched",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::AnyInstance,
        names: &["hit"],
    },
    EventSpec {
        event: "TouchEnded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("BasePart"),
        names: &["hit"],
    },
    EventSpec {
        event: "HealthChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &["health"],
    },
    EventSpec {
        event: "StateChanged",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &["oldState", "newState"],
    },
    EventSpec {
        event: "Running",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &["speed"],
    },
    EventSpec {
        event: "Seated",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &["active", "seatPart"],
    },
    EventSpec {
        event: "MoveToFinished",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &["reached"],
    },
    EventSpec {
        event: "Equipped",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Tool"),
        names: &["mouse"],
    },
    EventSpec {
        event: "FocusLost",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("TextBox"),
        names: &["enterPressed"],
    },
    EventSpec {
        event: "FocusLost",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("TextBox"),
        names: &["enterPressed", "inputObject"],
    },
    EventSpec {
        event: "Chatted",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &["message"],
    },
    EventSpec {
        event: "Chatted",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("Player"),
        names: &["message", "recipient"],
    },
    EventSpec {
        event: "Triggered",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("TextChatCommand"),
        names: &["textSource", "message"],
    },
    EventSpec {
        event: "Triggered",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("ProximityPrompt"),
        names: &["player"],
    },
    EventSpec {
        event: "MessageReceived",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("TextChatService"),
        names: &["textChatMessage"],
    },
    EventSpec {
        event: "SendingMessage",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("TextChatService"),
        names: &["textChatMessage"],
    },
    EventSpec {
        event: "AncestryChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::AnyInstance,
        names: &["child"],
    },
    EventSpec {
        event: "AncestryChanged",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::AnyInstance,
        names: &["child", "parent"],
    },
    EventSpec {
        event: "AttributeChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::AnyInstance,
        names: &["attribute"],
    },
    EventSpec {
        event: "MessageOut",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("LogService"),
        names: &["message", "messageType"],
    },
    EventSpec {
        event: "KeyframeReached",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("KeyframeMarker"),
        names: &["keyframeName"],
    },
    EventSpec {
        event: "Completed",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Tween"),
        names: &["playbackState"],
    },
    EventSpec {
        event: "ProcessReceipt",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("MarketplaceService"),
        names: &["receiptInfo"],
    },
    EventSpec {
        event: "PromptGamePassPurchaseFinished",
        arity: Arity::Exact(3),
        receiver: ReceiverRule::Service("MarketplaceService"),
        names: &["player", "gamePassId", "wasPurchased"],
    },
    EventSpec {
        event: "PromptPurchaseFinished",
        arity: Arity::Exact(3),
        receiver: ReceiverRule::Service("MarketplaceService"),
        names: &["player", "assetId", "wasPurchased"],
    },
    EventSpec {
        event: "OnServerEvent",
        arity: Arity::AtLeast(1),
        receiver: ReceiverRule::Classes(&["RemoteEvent", "UnreliableRemoteEvent"]),
        names: &["player"],
    },
    EventSpec {
        event: "OnServerInvoke",
        arity: Arity::AtLeast(1),
        receiver: ReceiverRule::Class("RemoteFunction"),
        names: &["player"],
    },
    EventSpec {
        event: "MouseClick",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("ClickDetector"),
        names: &["player"],
    },
    EventSpec {
        event: "BindAction",
        arity: Arity::Exact(3),
        receiver: ReceiverRule::Service("ContextActionService"),
        names: &["actionName", "inputState", "inputObject"],
    },
];

/// One parameter renamed by a callback rule.
pub(crate) struct CallbackMatch {
    pub(crate) symbol: crate::semantic::SymbolId,
    pub(crate) name: String,
    pub(crate) instance: Option<KnownInstance>,
}

pub(crate) fn match_call(
    context: &MatchContext<'_, '_>,
    call: &FunctionCall,
) -> Vec<CallbackMatch> {
    let Some((method, prefix)) = method_call_parts(call) else {
        return Vec::new();
    };
    let method = method.get_name().as_str();
    if matches!(method, "Connect" | "Once") {
        let Some(receiver) = receiver_of_prefix(prefix) else {
            return Vec::new();
        };
        let Some(function) = first_function_argument(call) else {
            return Vec::new();
        };
        let spec = find_spec(
            context,
            receiver.event.get_name(),
            function.parameters_count(),
            receiver.base,
        );
        return spec.map_or_else(Vec::new, |spec| build(context, spec, function));
    }
    if method == "BindAction" {
        let Some(function) = first_function_argument(call) else {
            return Vec::new();
        };
        let spec = find_spec(
            context,
            "BindAction",
            function.parameters_count(),
            Some(prefix),
        );
        return spec.map_or_else(Vec::new, |spec| build(context, spec, function));
    }
    Vec::new()
}

pub(crate) fn match_assign(
    context: &MatchContext<'_, '_>,
    assignment: &AssignStatement,
) -> Vec<CallbackMatch> {
    let mut matches = Vec::new();
    for (variable, value) in assignment.iter_variables().zip(assignment.iter_values()) {
        let Variable::Field(field) = variable else {
            continue;
        };
        let Some(function) = function_expression(value) else {
            continue;
        };
        let spec = find_spec(
            context,
            field.get_field().get_name(),
            function.parameters_count(),
            Some(field.get_prefix()),
        );
        if let Some(spec) = spec {
            matches.extend(build(context, spec, function));
        }
    }
    matches
}

struct CallbackReceiver<'a> {
    event: &'a Identifier,
    base: Option<&'a Prefix>,
}

fn receiver_of_prefix(prefix: &Prefix) -> Option<CallbackReceiver<'_>> {
    match prefix {
        Prefix::Field(field) => Some(CallbackReceiver {
            event: field.get_field(),
            base: Some(field.get_prefix()),
        }),
        Prefix::Identifier(identifier) => Some(CallbackReceiver {
            event: identifier,
            base: None,
        }),
        _ => None,
    }
}

fn find_spec(
    context: &MatchContext<'_, '_>,
    event: &str,
    arity: usize,
    base: Option<&Prefix>,
) -> Option<&'static EventSpec> {
    EVENTS.iter().find(|spec| {
        spec.event == event && spec.arity.matches(arity) && spec.receiver.matches(context, base)
    })
}

fn first_function_argument(call: &FunctionCall) -> Option<&FunctionExpression> {
    match call.get_arguments() {
        crate::nodes::Arguments::Tuple(tuple) => tuple.iter_values().find_map(function_expression),
        crate::nodes::Arguments::String(_) | crate::nodes::Arguments::Table(_) => None,
    }
}

fn function_expression(expression: &Expression) -> Option<&FunctionExpression> {
    match unwrap_expression(expression) {
        Expression::Function(function) => Some(function),
        _ => None,
    }
}

fn build(
    context: &MatchContext<'_, '_>,
    spec: &EventSpec,
    function: &FunctionExpression,
) -> Vec<CallbackMatch> {
    let parameters: Vec<&TypedIdentifier> = function.iter_parameters().collect();
    let mut matches = Vec::new();
    for (index, name) in spec.names.iter().enumerate() {
        let Some(parameter) = parameters.get(index) else {
            break;
        };
        let Some(symbol) = context.model.resolve_identifier(parameter.get_identifier()) else {
            continue;
        };
        let info = context.model.symbol(symbol);
        if info.kind == crate::semantic::SymbolKind::Global
            || info.is_implicit()
            || info.name == "_"
            || info.name == crate::rules::rename::globals::ENVIRONMENT_NAME
        {
            continue;
        }
        let Some(name) = context.name(name, NameKind::Default) else {
            continue;
        };
        matches.push(CallbackMatch {
            symbol,
            instance: instance_for_parameter(&name),
            name,
        });
    }
    matches
}

fn instance_for_parameter(name: &str) -> Option<KnownInstance> {
    let class = match name {
        "player" => "Player",
        "character" => "Model",
        "humanoid" => "Humanoid",
        "hit" | "part" => "BasePart",
        "mouse" => "Mouse",
        "input" => "InputObject",
        "textChatMessage" => "TextChatMessage",
        _ => return None,
    };
    Some(KnownInstance::Instance(class.to_owned()))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn arity_and_class_shapes_are_checked() {
        assert!(Arity::Exact(1).matches(1));
        assert!(!Arity::Exact(1).matches(2));
        assert!(Arity::AtLeast(1).matches(3));
        assert!(!Arity::AtLeast(2).matches(1));

        assert!(class_matches(Some("Player"), "Player"));
        assert!(class_matches(Some("Part"), "BasePart"));
        assert!(class_matches(Some("MeshPart"), "BasePart"));
        assert!(class_matches(Some("Character"), "Model"));
        assert!(!class_matches(Some("Model"), "Player"));
        assert!(!class_matches(None, "Player"));
    }

    #[test]
    fn every_event_spec_has_a_name_and_known_receiver_shape() {
        for spec in EVENTS {
            assert!(!spec.event.is_empty());
            assert!(!spec.names.is_empty());
            match spec.arity {
                Arity::Exact(count) => assert_eq!(count, spec.names.len()),
                Arity::AtLeast(count) => assert!(count <= spec.names.len()),
            }
        }
    }
}
