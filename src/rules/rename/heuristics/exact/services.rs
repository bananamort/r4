//! Rule 1: closed Roblox services from `game`.
//!
//! `GetService`/`FindService` strings, immutable `game.<Service>` reads, and
//! immutable bare roots/services are validated against the closed engine
//! Service catalog.

use crate::nodes::{Expression, Identifier};

use super::super::support::{method_call_parts, single_string_argument, unwrap_expression};
use super::super::{plain, CandidateMatch, CandidateOrigin, MatchContext, NameKind};
use super::catalog::{is_roblox_service, ROBLOX_SERVICES};

const ROBLOX_ROOTS: &[&str] = &["game", "script", "workspace"];

fn match_bare_identifier(
    context: &MatchContext<'_, '_>,
    identifier: &Identifier,
) -> Option<CandidateMatch> {
    for root in ROBLOX_ROOTS {
        if context
            .model
            .identifier_resolves_to_global(identifier, root)
            && context.model.global_binding_is_stable(root)
        {
            return Some(plain(
                (*root).to_owned(),
                CandidateOrigin::Exact,
                NameKind::Default,
            ));
        }
    }

    for service in ROBLOX_SERVICES {
        if context
            .model
            .identifier_resolves_to_global(identifier, service)
            && context.model.global_binding_is_stable(service)
        {
            return Some(plain(
                (*service).to_owned(),
                CandidateOrigin::Exact,
                NameKind::Service,
            ));
        }
    }

    None
}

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
            let service = field.get_field().get_name().as_str();
            let service = if service == "workspace" {
                "Workspace"
            } else {
                service
            };
            is_roblox_service(service).then_some(plain(
                service.to_owned(),
                CandidateOrigin::Exact,
                NameKind::Service,
            ))
        }
        Expression::Identifier(identifier) => match_bare_identifier(context, identifier),
        _ => None,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn suggested_name(code: &str) -> Option<String> {
        let (block, model) = analyze_luau_with_tokens(code);
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("the service test program must analyze")
            .into_iter()
            .find(|suggestion| suggestion.current_name == "a")
            .map(|suggestion| suggestion.suggested_name)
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
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }
        for code in [
            "local a = game:GetService(\"FakeService\")",
            "local a = game:GetService(\"CharacterService\")",
            "local a = game.CharacterService",
            "local a = self:GetService(\"Players\")",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }

    #[test]
    fn bare_roots_services_and_game_workspace_are_exact() {
        for (code, expected) in [
            ("local a = game", "game"),
            ("local a = workspace", "workspace"),
            ("local a = script", "script"),
            ("local a = Workspace", "Workspace"),
            ("local a = Players", "Players"),
            ("local a = ReplicatedStorage", "ReplicatedStorage"),
            ("local a = game.workspace", "Workspace"),
            ("local a = game.Workspace", "Workspace"),
        ] {
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }
        for code in [
            "local a = Vector3",
            "local a = FakeService",
            "local a = script.Parent",
            "local a = self",
            "local a = game:GetService(\"FakeService\")",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }

    #[test]
    fn bare_roots_follow_immutable_alias_chains() {
        for (code, expected) in [
            ("local g = game\nlocal a = g", "game"),
            ("local w = workspace\nlocal a = w", "workspace"),
            ("local s = script\nlocal a = s", "script"),
            ("local p = Players\nlocal a = p", "Players"),
        ] {
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }
    }

    #[test]
    fn bare_roots_fail_closed_when_unstable() {
        for code in [
            "local game = {}\nlocal a = game",
            "game = {}\nlocal a = game",
            "load('return 1')\nlocal a = game",
            "local workspace = {}\nlocal a = workspace",
            "workspace = {}\nlocal a = workspace",
            "local script = {}\nlocal a = script",
            "local Players = {}\nlocal a = Players",
            "Players = {}\nlocal a = Players",
        ] {
            assert_eq!(suggested_name(code), None, "`{code}` must fail closed");
        }
    }

    #[test]
    fn game_workspace_tracks_the_workspace_class_for_chains() {
        let (block, model) = analyze_luau_with_tokens(
            "local w = game.workspace\nlocal a = w.CurrentCamera\nreturn w, a",
        );
        let suggestions = crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("the workspace chain must suggest");
        let w = suggestions
            .iter()
            .find(|suggestion| suggestion.current_name == "w")
            .map(|suggestion| suggestion.suggested_name.as_str());
        let a = suggestions
            .iter()
            .find(|suggestion| suggestion.current_name == "a")
            .map(|suggestion| suggestion.suggested_name.as_str());
        assert_eq!(w, Some("Workspace"));
        assert_eq!(a, Some("camera"));
    }
}
