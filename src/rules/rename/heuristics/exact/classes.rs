//! Rule 3: closed engine class lookups (`*OfClass` / `*WhichIsA`).

use crate::nodes::Expression;

use super::super::support::{first_string_argument, method_call_parts, unwrap_expression};
use super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};
use super::catalog::is_roblox_class;

const CLASS_METHODS: &[&str] = &[
    "FindFirstChildOfClass",
    "FindFirstChildWhichIsA",
    "FindFirstAncestorOfClass",
    "FindFirstAncestorWhichIsA",
];

pub(crate) fn match_expression(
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

    let method = method.get_name().as_str();
    if !CLASS_METHODS.contains(&method) {
        return None;
    }
    let class = first_string_argument(call)?;
    is_roblox_class(&class).then_some(plain(class, CandidateOrigin::Exact, NameKind::Default))
}

#[cfg(test)]
mod test {
    use super::*;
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
    fn class_catalog_is_closed_and_real_classes_are_exact() {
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
                "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Humanoid\")",
                "humanoid",
            ),
            (
                "local part: Part = nil\nlocal a = part:FindFirstAncestorWhichIsA(\"Model\")",
                "model",
            ),
            (
                "local model: Model = nil\nlocal a = model:FindFirstChildWhichIsA(\"BasePart\")",
                "basePart",
            ),
        ] {
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }
        for code in [
            "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"FakeClass\")",
            "local model: Model = nil\nlocal a = model:FindFirstChildWhichIsA(\"humanoid\")",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }
}
