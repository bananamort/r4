//! Rule 3: closed engine class lookups (`*OfClass` / `*WhichIsA`), split into
//! ancestor lookups and receiver-aware child lookups.

mod ancestors;
mod children;

use crate::nodes::Expression;

use super::super::{CandidateMatch, MatchContext};

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    ancestors::match_expression(context, expression)
        .or_else(|| children::match_expression(context, expression))
}

#[cfg(test)]
mod test {
    use super::super::catalog::is_roblox_class;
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

    #[test]
    fn child_class_lookups_qualify_distinct_named_receivers() {
        let code = r#"
            local mainTarget: Instance = nil
            local otherTarget: Instance = nil
            local a = mainTarget:FindFirstChildWhichIsA("Frame")
            local b = otherTarget:FindFirstChildWhichIsA("Frame")
            return a, b
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let suggestions: std::collections::HashMap<_, _> =
            crate::rules::rename::heuristics::suggest_names(&block, &model)
                .expect("receiver-qualified class lookups must suggest")
                .into_iter()
                .map(|suggestion| (suggestion.current_name, suggestion.suggested_name))
                .collect();
        assert_eq!(
            suggestions.get("a").map(String::as_str),
            Some("mainTargetFrame")
        );
        assert_eq!(
            suggestions.get("b").map(String::as_str),
            Some("otherTargetFrame")
        );

        assert_eq!(
            suggested_name(
                "local x: Instance = nil\nlocal a = x:FindFirstChildWhichIsA(\"Frame\")"
            )
            .as_deref(),
            Some("frame")
        );
    }
}
