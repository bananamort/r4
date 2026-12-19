//! Rule 1: closed Roblox services and engine roots.
//!
//! DataModel service lookups (`GetService`/`FindService`, `game.<Service>`,
//! `game['Run Service']`) and bare Luau engine root aliases live in separate
//! cohesive sub-modules.

mod lookup;
mod roots;

use crate::nodes::Expression;

use super::super::{CandidateMatch, MatchContext};

pub(crate) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    lookup::match_expression(context, expression)
        .or_else(|| roots::match_expression(context, expression))
}

#[cfg(test)]
mod test {
    use super::super::catalog::is_roblox_service;
    use crate::rules::test_support::analyze_luau_with_tokens;
    use crate::{Dialect, Parser};

    fn suggested_name(code: &str) -> Option<String> {
        let (block, model) = analyze_luau_with_tokens(code);
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .expect("the service test program must analyze")
            .into_iter()
            .find(|suggestion| suggestion.current_name == "a")
            .map(|suggestion| suggestion.suggested_name)
    }

    fn suggested_name_in(code: &str, dialect: Dialect) -> Option<String> {
        let (block, model) = Parser::default()
            .dialect(dialect)
            .parse_analyzed(code)
            .unwrap_or_else(|error| panic!("`{code}` must analyze as {dialect:?}: {error}"));
        crate::rules::rename::heuristics::suggest_names(&block, &model)
            .unwrap_or_else(|error| panic!("`{code}` must suggest as {dialect:?}: {error}"))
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
    fn get_service_dot_and_bracket_reads_use_the_closed_catalog() {
        for (code, expected) in [
            ("local a = game:GetService(\"Debris\")", "Debris"),
            ("local a = game:FindService(\"VRService\")", "VRService"),
            ("local a = game:GetService(\"IXPService\")", "IXPService"),
            ("local a = game.Chat", "Chat"),
            ("local g = game\nlocal a = g.GuiService", "GuiService"),
            ("local a = game['Run Service']", "RunService"),
            ("local a = game[\"Players\"]", "Players"),
            ("local a = game['workspace']", "Workspace"),
        ] {
            assert_eq!(suggested_name(code).as_deref(), Some(expected), "`{code}`");
        }
        for code in [
            "local a = game:GetService(\"FakeService\")",
            "local a = game:GetService(\"CharacterService\")",
            "local a = game.CharacterService",
            "local a = game['Fake Service']",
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
    fn bare_roots_and_services_are_luau_only() {
        for dialect in [
            Dialect::Lua51,
            Dialect::Lua52,
            Dialect::Lua53,
            Dialect::Lua54,
            Dialect::LuaJit,
            Dialect::Default,
        ] {
            for code in [
                "local a = game",
                "local a = workspace",
                "local a = script",
                "local a = Workspace",
                "local a = Players",
                "local a = ReplicatedStorage",
                "local g = game\nlocal a = g",
            ] {
                assert_eq!(
                    suggested_name_in(code, dialect),
                    None,
                    "`{code}` must stay an ambient global as {dialect:?}"
                );
            }
            assert_eq!(
                suggested_name_in("local a = game:GetService(\"Players\")", dialect).as_deref(),
                Some("Players"),
                "explicit service access must still resolve as {dialect:?}"
            );
        }

        for (code, expected) in [
            ("local a = game", "game"),
            ("local a = workspace", "workspace"),
            ("local a = Players", "Players"),
            ("local a = ReplicatedStorage", "ReplicatedStorage"),
        ] {
            assert_eq!(
                suggested_name_in(code, Dialect::Luau).as_deref(),
                Some(expected),
                "`{code}` must remain exact in Luau"
            );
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
