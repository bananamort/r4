//! Shared expression helpers and the small Roblox name tables.

use crate::nodes::{
    Arguments, BinaryOperator, Expression, FunctionCall, Identifier, Prefix, StringExpression,
};

/// Service names that may appear directly as globals in Roblox scripts.
pub(crate) const ROBLOX_SERVICES: &[&str] = &[
    "Players",
    "RunService",
    "UserInputService",
    "ContextActionService",
    "CollectionService",
    "MarketplaceService",
    "TextChatService",
    "LogService",
    "DataStoreService",
    "GroupService",
    "TweenService",
    "ReplicatedStorage",
    "ReplicatedFirst",
    "ServerStorage",
    "ServerScriptService",
    "StarterPlayer",
    "StarterGui",
    "StarterPack",
    "Lighting",
    "SoundService",
    "HttpService",
    "TeleportService",
    "MemoryStoreService",
    "MessagingService",
    "PhysicsService",
    "PathfindingService",
    "ProximityPromptService",
    "BadgeService",
    "AssetService",
    "InsertService",
    "LocalizationService",
    "Teams",
];

/// Roblox class names that a Luau annotation can prove for an Instance.
pub(crate) const ROBLOX_INSTANCE_TYPES: &[&str] = &[
    "Instance",
    "DataModel",
    "Workspace",
    "Player",
    "Humanoid",
    "Model",
    "BasePart",
    "Part",
    "MeshPart",
    "UnionOperation",
    "Camera",
    "Script",
    "LocalScript",
    "ModuleScript",
    "ProximityPrompt",
    "ClickDetector",
    "Tool",
    "TextBox",
    "TextChatCommand",
    "Tween",
    "DataStore",
    "Folder",
    "Attachment",
    "Motor6D",
    "HumanoidRootPart",
    "RemoteEvent",
    "UnreliableRemoteEvent",
    "RemoteFunction",
    "BindableEvent",
    "BindableFunction",
    "Sound",
    "AnimationTrack",
    "KeyframeMarker",
    "KeyframeSequence",
    "GuiObject",
    "Frame",
    "TextLabel",
    "ImageLabel",
    "ScreenGui",
    "UIStroke",
    "ViewportFrame",
];

/// Strips parentheses and `:: Type` casts while preserving the expression.
pub(crate) fn unwrap_expression(mut expression: &Expression) -> &Expression {
    loop {
        match expression {
            Expression::Parenthese(parenthese) => {
                expression = parenthese.inner_expression();
            }
            Expression::TypeCast(cast) => {
                expression = cast.get_expression();
            }
            _ => return expression,
        }
    }
}

/// Returns the direct identifier of a prefix, rejecting chains and calls.
pub(crate) fn direct_identifier(prefix: &Prefix) -> Option<&Identifier> {
    match prefix {
        Prefix::Identifier(identifier) => Some(identifier),
        _ => None,
    }
}

/// Splits a method call into its method name and receiver prefix.
pub(crate) fn method_call_parts(call: &FunctionCall) -> Option<(&Identifier, &Prefix)> {
    Some((call.get_method()?, call.get_prefix()))
}

/// Returns the UTF-8 value of a string expression, failing on invalid bytes.
pub(crate) fn string_value(string: &StringExpression) -> Option<String> {
    std::str::from_utf8(string.get_value())
        .ok()
        .map(str::to_owned)
}

/// Folds a string literal and `..` concatenations into one string.
pub(crate) fn constant_string(expression: &Expression) -> Option<String> {
    match unwrap_expression(expression) {
        Expression::String(string) => string_value(string),
        Expression::Binary(binary) if binary.operator() == BinaryOperator::Concat => {
            let left = constant_string(binary.left())?;
            let right = constant_string(binary.right())?;
            Some(left + &right)
        }
        _ => None,
    }
}

/// Returns the first argument when it is a string literal.
pub(crate) fn first_string_argument(call: &FunctionCall) -> Option<String> {
    match call.get_arguments() {
        Arguments::String(string) => string_value(string),
        Arguments::Tuple(tuple) => tuple.iter_values().next().and_then(constant_string),
        Arguments::Table(_) => None,
    }
}

/// Returns the only argument when it is a string literal.
pub(crate) fn single_string_argument(call: &FunctionCall) -> Option<String> {
    match call.get_arguments() {
        Arguments::String(string) => string_value(string),
        Arguments::Tuple(tuple) => {
            let mut values = tuple.iter_values();
            match (values.next(), values.next()) {
                (Some(expression), None) => constant_string(expression),
                _ => None,
            }
        }
        Arguments::Table(_) => None,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::parse;

    #[test]
    fn constant_folding_handles_concat_and_casts() {
        let block = parse("local a = \"Left\" .. \" Arm\"\nlocal b = (\"AK\" .. \"-47\")");
        let mut expressions = Vec::new();
        for statement in block.iter_statements() {
            if let crate::nodes::Statement::LocalAssign(assignment) = statement {
                expressions.extend(assignment.iter_values());
            }
        }
        assert_eq!(constant_string(expressions[0]).as_deref(), Some("Left Arm"));
        assert_eq!(constant_string(expressions[1]).as_deref(), Some("AK-47"));
    }
}
