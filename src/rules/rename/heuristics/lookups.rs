//! Rules 2-4: child, class and attribute lookups on tracked Instances.
//!
//! `*OfClass`/`*WhichIsA` arguments are closed engine Class names, so they are
//! exact. Child and attribute keys are user-authored open strings and must earn
//! acceptance from the sanitizer and vocabulary decoder.

use crate::nodes::Expression;

use super::catalog::is_roblox_class;
use super::support::{first_string_argument, method_call_parts, unwrap_expression};
use super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};

const CHILD_METHODS: &[&str] = &["FindFirstChild", "WaitForChild", "FindFirstAncestor"];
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
    if CLASS_METHODS.contains(&method) {
        let class = first_string_argument(call)?;
        return is_roblox_class(&class).then_some(plain(
            class,
            CandidateOrigin::Exact,
            NameKind::Default,
        ));
    }
    if CHILD_METHODS.contains(&method) || method == "GetAttribute" {
        let name = first_string_argument(call)?;
        return Some(plain(name, CandidateOrigin::OpenString, NameKind::Default));
    }
    None
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn renamed_name(code: &str) -> Option<String> {
        let (mut block, model) = analyze_luau_with_tokens(code);
        let report = super::super::rename_by_heuristics(&mut block, &model)
            .expect("the lookup test program must rename");
        report
            .renames
            .iter()
            .find(|rename| rename.old_name == "a")
            .map(|rename| rename.new_name.clone())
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
            assert_eq!(renamed_name(code).as_deref(), Some(expected), "`{code}`");
        }
        for code in [
            "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"FakeClass\")",
            "local model: Model = nil\nlocal a = model:FindFirstChildWhichIsA(\"humanoid\")",
        ] {
            assert_eq!(renamed_name(code), None, "`{code}` must fail closed");
        }
    }

    #[test]
    fn child_and_attribute_keys_stay_open_strings() {
        for (code, expected) in [
            (
                "local model: Model = nil\nlocal a = model:FindFirstChild(\"MaxHealth\")",
                "maxHealth",
            ),
            (
                "local model: Model = nil\nlocal a = model:WaitForChild(\"tmp\")",
                "tmp",
            ),
        ] {
            let actual = renamed_name(code);
            if expected == "tmp" {
                assert_eq!(actual, None, "`{code}` must reject the abbreviation");
            } else {
                assert_eq!(actual.as_deref(), Some(expected), "`{code}`");
            }
        }
    }
}
