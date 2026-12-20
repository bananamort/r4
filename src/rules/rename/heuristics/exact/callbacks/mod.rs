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
    InstanceClasses(&'static [&'static str]),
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
            Self::InstanceClasses(classes) => {
                matches!(&instance, KnownInstance::Instance(_))
                    && classes
                        .iter()
                        .copied()
                        .any(|class| class_matches(instance.class(), class))
            }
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
    pub(super) names: &'static [Option<&'static str>],
}

const EVENTS: &[EventSpec] = &[
    EventSpec {
        kind: EventKind::Signal,
        event: "PlayerAdded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("Players"),
        names: &[Some("player")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PlayerRemoving",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("Players"),
        names: &[Some("player")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "CharacterAdded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &[Some("character")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "CharacterRemoving",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &[Some("character")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "CharacterAppearanceLoaded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &[Some("character")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Heartbeat",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &[Some("deltaTime")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "RenderStepped",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &[Some("deltaTime")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PreSimulation",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &[Some("deltaTime")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PostSimulation",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &[Some("deltaTime")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PreRender",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("RunService"),
        names: &[Some("deltaTime")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Stepped",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("RunService"),
        names: &[None, Some("deltaTime")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputBegan",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputBegan",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input"), Some("gameProcessed")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputEnded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputEnded",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input"), Some("gameProcessed")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "InputChanged",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input"), Some("gameProcessed")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchEnded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchEnded",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input"), Some("gameProcessed")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchStarted",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchStarted",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input"), Some("gameProcessed")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchMoved",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchMoved",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("input"), Some("gameProcessed")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchTap",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("touchPositions")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchTap",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("touchPositions"), Some("gameProcessed")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "LastInputTypeChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("UserInputService"),
        names: &[Some("lastInputType")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Touched",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::InstanceClasses(&["BasePart", "Humanoid", "Instance"]),
        names: &[Some("hit")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "TouchEnded",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::InstanceClasses(&["BasePart", "Instance"]),
        names: &[Some("hit")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "HealthChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &[Some("health")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "StateChanged",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &[Some("oldState"), Some("newState")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Running",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &[Some("speed")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Seated",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &[Some("active"), Some("seatPart")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "MoveToFinished",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Humanoid"),
        names: &[Some("reached")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Equipped",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Tool"),
        names: &[Some("mouse")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "FocusLost",
        arity: Arity::AtLeast(1),
        receiver: ReceiverRule::Class("TextBox"),
        names: &[Some("enterPressed")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Chatted",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Player"),
        names: &[Some("message")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Chatted",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("Player"),
        names: &[Some("message"), Some("recipient")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Triggered",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Class("TextChatCommand"),
        names: &[Some("textSource"), Some("message")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Triggered",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("ProximityPrompt"),
        names: &[Some("player")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "MessageReceived",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("TextChatService"),
        names: &[Some("textChatMessage")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "SendingMessage",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("TextChatService"),
        names: &[Some("textChatMessage")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "AttributeChanged",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::AnyInstance,
        names: &[Some("attribute")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "MessageOut",
        arity: Arity::Exact(2),
        receiver: ReceiverRule::Service("LogService"),
        names: &[Some("message"), Some("messageType")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "KeyframeReached",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("AnimationTrack"),
        names: &[Some("keyframeName")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "Completed",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("Tween"),
        names: &[Some("playbackState")],
    },
    EventSpec {
        kind: EventKind::Callback,
        event: "ProcessReceipt",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Service("MarketplaceService"),
        names: &[Some("receiptInfo")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PromptGamePassPurchaseFinished",
        arity: Arity::Exact(3),
        receiver: ReceiverRule::Service("MarketplaceService"),
        names: &[Some("player"), Some("gamePassId"), Some("wasPurchased")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "PromptPurchaseFinished",
        arity: Arity::Exact(3),
        receiver: ReceiverRule::Service("MarketplaceService"),
        names: &[Some("player"), Some("assetId"), Some("wasPurchased")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "OnServerEvent",
        arity: Arity::AtLeast(1),
        receiver: ReceiverRule::InstanceClasses(&[
            "RemoteEvent",
            "UnreliableRemoteEvent",
            "Instance",
        ]),
        names: &[Some("player")],
    },
    EventSpec {
        kind: EventKind::Callback,
        event: "OnServerInvoke",
        arity: Arity::AtLeast(1),
        receiver: ReceiverRule::InstanceClasses(&["RemoteFunction", "Instance"]),
        names: &[Some("player")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "MouseClick",
        arity: Arity::Exact(1),
        receiver: ReceiverRule::Class("ClickDetector"),
        names: &[Some("player")],
    },
    EventSpec {
        kind: EventKind::Signal,
        event: "BindAction",
        arity: Arity::Exact(3),
        receiver: ReceiverRule::Service("ContextActionService"),
        names: &[Some("actionName"), Some("inputState"), Some("inputObject")],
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
        let Some(name) = *name else {
            continue;
        };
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
            || context.model.try_is_immutable(symbol) != Some(true)
        {
            continue;
        }
        matches.push(CallbackMatch {
            symbol,
            instance: instance_for_parameter(name),
            text: name.to_owned(),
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

    fn suggested_map(code: &str) -> std::collections::HashMap<String, String> {
        let (block, model) = analyze_luau_with_tokens(code);
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("the callback test program must analyze")
            .into_iter()
            .map(|suggestion| (suggestion.current_name, suggestion.suggested_name))
            .collect()
    }

    fn suggested_name(code: &str) -> Option<String> {
        suggested_map(code).remove("a")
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
                "game['Run Service']['Stepped']:connect(function(t, a) print(t, a) end)",
                Some("deltaTime"),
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
            (
                "local box: TextBox = nil\nbox.FocusLost:Connect(function(a) print(a) end)",
                Some("enterPressed"),
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), expected, "`{code}`");
        }
        assert_eq!(instance_for_parameter("touchPositions"), None);

        let stepped =
            suggested_map("game['Run Service']['Stepped']:connect(function(t, a) print(t, a) end)");
        assert!(!stepped.contains_key("t"), "{stepped:?}");
        assert_eq!(stepped.get("a").map(String::as_str), Some("deltaTime"));

        let focus_lost = suggested_map(
            "local box: TextBox = nil\nbox.FocusLost:Connect(function(a, b) print(a, b) end)",
        );
        assert_eq!(
            focus_lost.get("a").map(String::as_str),
            Some("enterPressed")
        );
        assert!(!focus_lost.contains_key("b"), "{focus_lost:?}");

        for code in [
            "game['Run Service']['Stepped']:connect(function(a) print(a) end)",
            "local part: Part = nil\npart.AncestryChanged:Connect(function(a) print(a) end)",
            "local part: Part = nil\npart.AncestryChanged:Connect(function(a, b) print(a, b) end)",
            "local Players = game:GetService(\"Players\")\nPlayers.PlayerAdded = function(a) print(a) end",
            "local Players = game:GetService(\"Players\")\nfunction Players.PlayerAdded(a) print(a) end",
            "local remote: RemoteFunction = nil\nremote.OnServerInvoke:Connect(function(a) print(a) end)",
            "local MarketplaceService = game:GetService(\"MarketplaceService\")\nMarketplaceService.ProcessReceipt:Connect(function(a) print(a) end)",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }

    #[test]
    fn user_input_service_touch_arities_and_typed_services_use_service_rules() {
        for (code, expected) in [
            (
                "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService.TouchEnded:Connect(function(a) print(a) end)",
                Some("input"),
            ),
            (
                "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService.TouchStarted:Connect(function(a) print(a) end)",
                Some("input"),
            ),
            (
                "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService.TouchMoved:Connect(function(a) print(a) end)",
                Some("input"),
            ),
            (
                "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService.TouchTap:Connect(function(a) print(a) end)",
                Some("touchPositions"),
            ),
            (
                "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService.TouchEnded:Connect(function(a, b) print(a, b) end)",
                Some("input"),
            ),
            (
                "local service: UserInputService = nil\nservice.TouchEnded:Connect(function(a) print(a) end)",
                Some("input"),
            ),
            (
                "local service = game :: UserInputService\nservice.TouchStarted:Connect(function(a) print(a) end)",
                Some("input"),
            ),
            (
                "local players: Players = nil\nplayers.PlayerAdded:Connect(function(a) print(a) end)",
                Some("player"),
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), expected, "`{code}`");
        }
    }

    #[test]
    fn narrowed_event_receivers_reject_services_and_incompatible_classes() {
        for (code, expected) in [
            (
                "local part: BasePart = nil\npart.Touched:Connect(function(a) print(a) end)",
                "hit",
            ),
            (
                "local humanoid: Humanoid = nil\nhumanoid.Touched:Connect(function(a) print(a) end)",
                "hit",
            ),
            (
                "local parent: Instance = nil\nparent.Touched:Connect(function(a) print(a) end)",
                "hit",
            ),
            (
                "local parent: Instance = nil\nlocal hitbox = parent:WaitForChild(\"Hitbox\")\nhitbox.TouchEnded:Connect(function(a) print(a) end)",
                "hit",
            ),
            (
                "local remote: RemoteEvent = nil\nremote.OnServerEvent:Connect(function(a) print(a) end)",
                "player",
            ),
            (
                "local remote: UnreliableRemoteEvent = nil\nremote.OnServerEvent:Connect(function(a) print(a) end)",
                "player",
            ),
            (
                "local parent: Instance = nil\nparent.OnServerEvent:Connect(function(a) print(a) end)",
                "player",
            ),
            (
                "local remote: RemoteFunction = nil\nremote.OnServerInvoke = function(a) return a end",
                "player",
            ),
            (
                "local parent: Instance = nil\nparent.OnServerInvoke = function(a) return a end",
                "player",
            ),
            (
                "local Players = game:GetService(\"Players\")\nPlayers.AttributeChanged:Connect(function(a) print(a) end)",
                "attribute",
            ),
            (
                "game.AttributeChanged:Connect(function(a) print(a) end)",
                "attribute",
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }

        for code in [
            "local Players = game:GetService(\"Players\")\nPlayers.Touched:Connect(function(a) print(a) end)",
            "local Players = game:GetService(\"Players\")\nPlayers.TouchEnded:Connect(function(a) print(a) end)",
            "local ReplicatedStorage = game:GetService(\"ReplicatedStorage\")\nReplicatedStorage.OnServerEvent:Connect(function(a) print(a) end)",
            "local Players = game:GetService(\"Players\")\nPlayers.OnServerInvoke = function(a) return a end",
            "game.Touched:Connect(function(a) print(a) end)",
            "game.TouchEnded:Connect(function(a) print(a) end)",
            "game.OnServerEvent:Connect(function(a) print(a) end)",
            "game.OnServerInvoke = function(a) return a end",
            "local player: Player = nil\nplayer.Touched:Connect(function(a) print(a) end)",
            "local model: Model = nil\nmodel.Touched:Connect(function(a) print(a) end)",
            "local model: Model = nil\nmodel.TouchEnded:Connect(function(a) print(a) end)",
            "local humanoid: Humanoid = nil\nhumanoid.TouchEnded:Connect(function(a) print(a) end)",
            "local workspace: Workspace = nil\nworkspace.Touched:Connect(function(a) print(a) end)",
            "local part: Part = nil\npart.OnServerEvent:Connect(function(a) print(a) end)",
            "local remote: RemoteEvent = nil\nremote.OnServerInvoke = function(a) return a end",
            "local remote: RemoteFunction = nil\nremote.OnServerEvent:Connect(function(a) print(a) end)",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }

    #[test]
    fn reassigned_callback_parameters_fail_closed() {
        for code in [
            "local Players = game:GetService(\"Players\")\nPlayers.PlayerAdded:Connect(function(a)\n    a = other\n    print(a)\nend)",
            "local part: Part = nil\npart.Touched:Connect(function(a)\n    a = other\n    print(a)\nend)",
            "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService.TouchEnded:Connect(function(a)\n    a = other\n    print(a)\nend)",
            "local remote: RemoteFunction = nil\nremote.OnServerInvoke = function(a)\n    a = other\n    return a\nend",
            "local MarketplaceService = game:GetService(\"MarketplaceService\")\nfunction MarketplaceService.ProcessReceipt(a)\n    a = other\n    return a\nend",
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
            assert!(spec.names.iter().any(Option::is_some));
            for name in spec.names.iter().flatten() {
                assert!(!name.is_empty());
            }
            match spec.arity {
                Arity::Exact(count) => assert_eq!(count, spec.names.len()),
                Arity::AtLeast(count) => assert!(count <= spec.names.len()),
            }
        }
    }
}
