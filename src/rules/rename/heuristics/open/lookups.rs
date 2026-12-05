//! Rules 2 & 4: open-string child, ancestor and attribute lookups.

use crate::nodes::Expression;

use super::super::support::{first_string_argument, method_call_parts, unwrap_expression};
use super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};

const CHILD_METHODS: &[&str] = &["FindFirstChild", "WaitForChild", "FindFirstAncestor"];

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
    if CHILD_METHODS.contains(&method) || method == "GetAttribute" {
        let name = first_string_argument(call)?;
        return Some(plain(name, CandidateOrigin::OpenString, NameKind::Default));
    }
    None
}

#[cfg(test)]
mod test {
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn suggested_name(code: &str) -> Option<String> {
        let (block, model) = analyze_luau_with_tokens(code);
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("the lookup test program must analyze")
            .into_iter()
            .find(|suggestion| suggestion.current_name == "a")
            .map(|suggestion| suggestion.suggested_name)
    }

    #[test]
    fn child_and_attribute_keys_stay_open_strings() {
        assert_eq!(
            suggested_name(
                "local model: Model = nil\nlocal a = model:FindFirstChild(\"MaxHealth\")"
            )
            .as_deref(),
            Some("maxHealth")
        );
        assert_eq!(
            suggested_name("local model: Model = nil\nlocal a = model:WaitForChild(\"tmp\")"),
            None,
            "abbreviations must fail closed"
        );
        assert_eq!(
            suggested_name("local char: Model = nil\nlocal a = char:GetAttribute(\"ID\")")
                .as_deref(),
            Some("id")
        );
    }
}
