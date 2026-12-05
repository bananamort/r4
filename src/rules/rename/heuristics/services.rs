//! Rule 1: closed Roblox services from `game`.
//!
//! `GetService`/`FindService` strings and immutable `game.<Service>` reads are
//! validated against the audited engine Service catalog. A spelling outside
//! that catalog is not a service, so the rule fails closed instead of trusting
//! arbitrary user text.

use crate::nodes::Expression;

use super::catalog::is_roblox_service;
use super::support::{method_call_parts, single_string_argument, unwrap_expression};
use super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    match unwrap_expression(expression) {
        Expression::Call(call) => {
            let (method, prefix) = method_call_parts(call)?;
            if !matches!(method.get_name().as_str(), "GetService" | "FindService") {
                return None;
            }
            let receiver = context.tracker.infer_prefix(prefix)?;
            if !receiver.is_data_model() {
                return None;
            }
            let service = single_string_argument(call)?;
            is_roblox_service(&service).then_some(plain(
                service,
                CandidateOrigin::Exact,
                NameKind::Service,
            ))
        }
        Expression::Field(field) => {
            let receiver = context.tracker.infer_prefix(field.get_prefix())?;
            if !receiver.is_data_model() {
                return None;
            }
            let service = field.get_field().get_name();
            is_roblox_service(service).then_some(plain(
                service.to_owned(),
                CandidateOrigin::Exact,
                NameKind::Service,
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn renamed_name(code: &str) -> Option<String> {
        let (mut block, model) = analyze_luau_with_tokens(code);
        let report = super::super::rename_by_heuristics(&mut block, &model)
            .expect("the service test program must rename");
        report
            .renames
            .iter()
            .find(|rename| rename.old_name == "a")
            .map(|rename| rename.new_name.clone())
    }

    #[test]
    fn real_services_are_closed_catalog_members() {
        for service in [
            "Players",
            "Debris",
            "Chat",
            "GuiService",
            "VRService",
            "IXPService",
            "ReplicatedStorage",
            "Workspace",
            "DataStoreService",
            "TextChatService",
        ] {
            assert!(is_roblox_service(service), "`{service}` must be a service");
        }
        for service in [
            "FakeService",
            "CharacterService",
            "Service1",
            "MyService",
            "HTTPservice",
        ] {
            assert!(
                !is_roblox_service(service),
                "`{service}` must not be a service"
            );
        }
    }

    #[test]
    fn get_service_and_game_field_reads_use_the_closed_catalog() {
        for (code, expected) in [
            ("local a = game:GetService(\"Debris\")", "Debris"),
            ("local a = game:FindService(\"VRService\")", "VRService"),
            ("local a = game:GetService(\"IXPService\")", "IXPService"),
            ("local a = game.Chat", "Chat"),
            ("local g = game\nlocal a = g.GuiService", "GuiService"),
        ] {
            assert_eq!(renamed_name(code).as_deref(), Some(expected), "`{code}`");
        }
        for code in [
            "local a = game:GetService(\"FakeService\")",
            "local a = game:GetService(\"CharacterService\")",
            "local a = game.CharacterService",
            "local a = self:GetService(\"Players\")",
        ] {
            assert_eq!(renamed_name(code), None, "`{code}` must fail closed");
        }
    }
}
