//! Rule 9: fixed-signature event signals, ContextActionService bindings, and
//! assignable callback handlers.

mod bind_action;
mod handlers;
mod signals;

use crate::nodes::{
    AssignStatement, Expression, FunctionCall, FunctionExpression, FunctionStatement, Prefix,
    TypedIdentifier,
};

use super::super::support::unwrap_expression;
use super::super::tracker::KnownInstance;
use super::super::MatchContext;
use super::class_matches;

#[derive(Clone, Copy)]
pub(super) enum Arity {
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
pub(super) enum ReceiverRule {
    AnyInstance,
    Service(&'static str),
    Class(&'static str),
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
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EventKind {
    Signal,
    Callback,
}

pub(super) struct EventSpec {
    pub(super) event: &'static str,
    pub(super) kind: EventKind,
    pub(super) arity: Arity,
    pub(super) receiver: ReceiverRule,
    pub(super) names: &'static [&'static str],
}

const EVENTS: &[EventSpec] = &[
    EventSpec {
        kind: EventKind::Signal,
        event: "PlayerAdded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("Players"),
        names: &["player"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PlayerRemoving",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("Players"),
        names: &["player"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "CharacterAdded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &["character"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "CharacterRemoving",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &["character"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "CharacterAppearanceLoaded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &["character"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Heartbeat",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["deltaTime"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "RenderStepped",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["deltaTime"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PreSimulation",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["deltaTime"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PostSimulation",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["deltaTime"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PreRender",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["deltaTime"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Stepped",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &["time"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Stepped",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("RunService"),
        names: &["time", "deltaTime"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputBegan",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputBegan",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputEnded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputEnded",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputChanged",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchEnded",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchStarted",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchMoved",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["input", "gameProcessed"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchTap",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["touchPositions", "gameProcessed"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "LastInputTypeChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &["lastInputType"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Touched",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::AnyInstance,
        names: &["hit"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchEnded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::AnyInstance,
        names: &["hit"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "HealthChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &["health"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "StateChanged",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &["oldState", "newState"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Running",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &["speed"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Seated",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &["active", "seatPart"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "MoveToFinished",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &["reached"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Equipped",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Tool"),
        names: &["mouse"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "FocusLost",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("TextBox"),
        names: &["enterPressed"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "FocusLost",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("TextBox"),
        names: &["enterPressed", "inputObject"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Chatted",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &["message"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Chatted",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("Player"),
        names: &["message", "recipient"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Triggered",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("TextChatCommand"),
        names: &["textSource", "message"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Triggered",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("ProximityPrompt"),
        names: &["player"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "MessageReceived",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("TextChatService"),
        names: &["textChatMessage"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "SendingMessage",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("TextChatService"),
        names: &["textChatMessage"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "AncestryChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::AnyInstance,
        names: &["child"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "AncestryChanged",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::AnyInstance,
        names: &["child", "parent"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "AttributeChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::AnyInstance,
        names: &["attribute"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "MessageOut",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("LogService"),
        names: &["message", "messageType"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "KeyframeReached",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("AnimationTrack"),
        names: &["keyframeName"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Completed",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Tween"),
        names: &["playbackState"],
    },
    EventSpec {
        kind: EventKind::Callback,
        event: "ProcessReceipt",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("MarketplaceService"),
        names: &["receiptInfo"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PromptGamePassPurchaseFinished",
        arity: Arity::Exact(3),
        receiver: ReceiverRule::Service("MarketplaceService"),
        names: &["player", "gamePassId", "wasPurchased"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PromptPurchaseFinished",
        arity: Arity::Exact(3),
        receiver: ReceiverRule::Service("MarketplaceService"),
        names: &["player", "assetId", "wasPurchased"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "OnServerEvent",
        arity: Arity::AtLeast(1),
        receiver: ReceiverRule::AnyInstance,
        names: &["player"],
    },
    EventSpec {
        kind: EventKind::Callback,
        event: "OnServerInvoke",
        arity: Arity::AtLeast(1),
        receiver: ReceiverRule::AnyInstance,
        names: &["player"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "MouseClick",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("ClickDetector"),
        names: &["player"],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "BindAction",
        arity: Arity::Exact(3),
        receiver: ReceiverRule::Service("ContextActionService"),
        names: &["actionName", "inputState", "inputObject"],
    },
];

/// One parameter suggested by a callback rule.
pub(crate) struct CallbackMatch {
    pub(crate) symbol: crate::semantic::SymbolId,
    pub(crate) text: String,
    pub(crate) instance: Option<KnownInstance>,
}

pub(crate) fn match_call(
    context: &MatchContext<'_, '_>,
    call: &FunctionCall,
) -> Vec<CallbackMatch> {
    let matches = signals::match_call(context, call);
    if !matches.is_empty() {
        return matches;
    }
    bind_action::match_call(context, call)
}

pub(crate) fn match_assign(
    context: &MatchContext<'_, '_>,
    assignment: &AssignStatement,
) -> Vec<CallbackMatch> {
    handlers::match_assign(context, assignment)
}

pub(crate) fn match_function(
    context: &MatchContext<'_, '_>,
    function: &FunctionStatement,
) -> Vec<CallbackMatch> {
    handlers::match_function(context, function)
}

pub(super) fn find_spec(
    context: &MatchContext<'_, '_>,
    kind: EventKind,
    event: &str,
    arity: usize,
    base: Option<&Prefix>,
) -> Option<&'static EventSpec> {
    EVENTS.iter().find(|spec| {
        spec.kind == kind
            && spec.event == event
            && spec.arity.matches(arity)
            && spec.receiver.matches(context, base)
    })
}

pub(super) fn first_function_argument(call: &FunctionCall) -> Option<&FunctionExpression> {
    match call.get_arguments() {
        crate::nodes::Arguments::Tuple(tuple) => tuple.iter_values().find_map(function_expression),
        crate::nodes::Arguments::String(_) | crate::nodes::Arguments::Table(_) => None,
    }
}

pub(super) fn function_expression(expression: &Expression) -> Option<&FunctionExpression> {
    match unwrap_expression(expression) {
        Expression::Function(function) => Some(function),
        _ => None,
    }
}

pub(super) fn build(
    context: &MatchContext<'_, '_>,
    spec: &EventSpec,
    function: &FunctionExpression,
) -> Vec<CallbackMatch> {
    let parameters: Vec<&TypedIdentifier> = function.iter_parameters().collect();
    build_parameters(context, spec, &parameters)
}

pub(super) fn build_parameters(
    context: &MatchContext<'_, '_>,
    spec: &EventSpec,
    parameters: &[&TypedIdentifier],
) -> Vec<CallbackMatch> {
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
        matches.push(CallbackMatch {
            symbol,
            instance: instance_for_parameter(name),
            text: (*name).to_owned(),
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
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn suggested_name(code: &str) -> Option<String> {
        let (block, model) = analyze_luau_with_tokens(code);
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("the callback test program must analyze")
            .into_iter()
            .find(|suggestion| suggestion.current_name == "a")
            .map(|suggestion| suggestion.suggested_name)
    }

    #[test]
    fn arity_and_class_shapes_are_checked() {
        assert!(Arity::Exact(1).matches(1));
        assert!(!Arity::Exact(1).matches(2));
        assert!(Arity::AtLeast(1).matches(3));
        assert!(!Arity::AtLeast(2).matches(1));

        assert!(class_matches(Some("Player"), "Player"));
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
            assert!(class_matches(Some(class), "BasePart"), "`{class}`");
        }
        assert!(!class_matches(Some("Character"), "Model"));
        assert!(!class_matches(Some("Model"), "Player"));
        assert!(!class_matches(None, "Player"));
    }

    #[test]
    fn assignable_callbacks_signals_connect_and_bracket_syntax_work() {
        for (code, expected) in [
            (
                "local Players = game:GetService(\"Players\")\nPlayers.PlayerAdded:Connect(function(a) print(a) end)",
                Some("player"),
            ),
            (
                "local part: Part = nil\npart.Touched:connect(function(a) print(a) end)",
                Some("hit"),
            ),
            (
                "game['Run Service']['Stepped']:connect(function(a) print(a) end)",
                Some("time"),
            ),
            (
                "local remote: RemoteFunction = nil\nremote.OnServerInvoke = function(a) return a end",
                Some("player"),
            ),
            (
                "local MarketplaceService = game:GetService(\"MarketplaceService\")\nMarketplaceService['ProcessReceipt'] = function(a) return a end",
                Some("receiptInfo"),
            ),
            (
                "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService.TouchTap:Connect(function(a, b) print(a, b) end)",
                Some("touchPositions"),
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), expected, "`{code}`");
        }
        assert_eq!(instance_for_parameter("touchPositions"), None);

        for code in [
            "local Players = game:GetService(\"Players\")\nPlayers.PlayerAdded = function(a) print(a) end",
            "local Players = game:GetService(\"Players\")\nfunction Players.PlayerAdded(a) print(a) end",
            "local remote: RemoteFunction = nil\nremote.OnServerInvoke:Connect(function(a) print(a) end)",
            "local MarketplaceService = game:GetService(\"MarketplaceService\")\nMarketplaceService.ProcessReceipt:Connect(function(a) print(a) end)",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }

    #[test]
    fn function_statements_and_keyframe_events_use_the_callback_catalog() {
        for (code, expected) in [
            (
                "local track: AnimationTrack = nil\ntrack.KeyframeReached:Connect(function(a) print(a) end)",
                "keyframeName",
            ),
            (
                "local remote: RemoteFunction = nil\nfunction remote.OnServerInvoke(a, item) return a, item end",
                "player",
            ),
            (
                "local MarketplaceService = game:GetService(\"MarketplaceService\")\nfunction MarketplaceService.ProcessReceipt(a) return a end",
                "receiptInfo",
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }

        for code in [
            "local marker: KeyframeMarker = nil\nmarker.KeyframeReached:Connect(function(a) print(a) end)",
            "local remote: RemoteFunction = nil\nfunction remote:OnServerInvoke(a) return a end",
            "local remote = {}\nfunction remote.OnServerInvoke(a) return a end",
            "function global_callback(a) return a end",
            "local obj = {}\nfunction obj.Sub.OnServerInvoke(a) return a end",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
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
