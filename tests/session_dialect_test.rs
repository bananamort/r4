//! Tests for the dialect recorded by [`r4::rules::Session`].
//!
//! A session must remember the dialect it was created with, record it on every
//! refreshed model, and expose it to dialect-sensitive passes. Otherwise a pass
//! would treat an explicitly parsed Lua 5.3/5.4 program as undetermined and
//! choose the wrong number model.

use r4::nodes::VariableAssignment;
use r4::rules::{canonicalize, Session, SessionError};
use r4::{Dialect, Parser};

const ALL_DIALECTS: [Dialect; 7] = [
    Dialect::Lua51,
    Dialect::Lua52,
    Dialect::Lua53,
    Dialect::Lua54,
    Dialect::LuaJit,
    Dialect::Luau,
    Dialect::Default,
];

fn session_with(code: &str, dialect: Dialect) -> Session {
    Session::parse_with(code, Parser::default().dialect(dialect))
        .unwrap_or_else(|error| panic!("failed to parse `{code}` as {dialect:?}: {error}"))
}

/// Invalidates the cached model through the model-less pass API without
/// changing the tree.
fn force_refresh(session: &mut Session) {
    session.apply(|_| {});
}

/// Inserts a statement through the model-less pass API, invalidating the cached
/// model so the next query must re-analyze a changed tree.
fn insert_marker(session: &mut Session) {
    session.apply(|block| {
        block.insert_statement(0, VariableAssignment::from_variable("__dialect_marker"));
    });
}

fn output(session: &Session) -> String {
    session.generate().trim().to_owned()
}

#[test]
fn parse_keeps_the_default_parser_dialect() {
    let expected = Parser::default().get_dialect();
    let mut session = Session::parse("return 1 + 2").expect("valid code");

    assert_eq!(session.dialect(), expected);
    assert_eq!(session.model().expect("analysis").dialect(), expected);

    force_refresh(&mut session);
    assert_eq!(session.dialect(), expected);
    assert_eq!(session.model().expect("re-analysis").dialect(), expected);
}

#[test]
fn parse_with_records_each_explicit_dialect() {
    let cases = [
        (Dialect::Lua51, "return 1 + 2"),
        (Dialect::Lua52, "goto done\n::done::\nreturn 0"),
        (Dialect::Lua53, "return 7 // 2, 1 | 2"),
        (Dialect::Lua54, "local x <const> = 1\nreturn x"),
        (Dialect::LuaJit, "goto done\n::done::\nreturn 0"),
        (
            Dialect::Luau,
            "local x: number = 1\nreturn if x > 0 then x else -x",
        ),
        (Dialect::Default, "return 1 + 2"),
    ];

    for (dialect, code) in cases {
        let mut session = session_with(code, dialect);
        assert_eq!(session.dialect(), dialect, "{dialect:?}");
        assert_eq!(
            session.model().expect("the session must analyze").dialect(),
            dialect,
            "{dialect:?}"
        );

        force_refresh(&mut session);
        assert_eq!(
            session
                .model()
                .expect("the session must re-analyze")
                .dialect(),
            dialect,
            "{dialect:?}"
        );
    }
}

#[test]
fn parse_with_uses_the_explicit_dialect_grammar() {
    let rejected = [
        (Dialect::Lua51, "::top::\ngoto top", "goto"),
        (Dialect::Lua51, "return 7 // 2", "floor division"),
        (Dialect::Lua51, "return 1 | 2", "bitwise operators"),
        (
            Dialect::Lua51,
            "local x <const> = 1\nreturn x",
            "local attributes",
        ),
        (
            Dialect::Lua51,
            "local x: number = 1\nreturn x",
            "type annotations",
        ),
        (
            Dialect::Lua51,
            "return if true then 1 else 2",
            "if-expressions",
        ),
        (Dialect::Lua52, "return 1 | 2", "bitwise operators"),
        (Dialect::Luau, "return 1 | 2", "bitwise operators"),
    ];

    for (dialect, code, feature) in rejected {
        match Session::parse_with(code, Parser::default().dialect(dialect)) {
            Ok(_) => panic!("{dialect:?} must reject {feature}: `{code}`"),
            Err(SessionError::Parse(error)) => {
                assert_eq!(
                    error.code(),
                    "parse/syntax",
                    "{dialect:?} must reject {feature} with a syntax error"
                );
            }
            Err(error) => panic!("{dialect:?} must reject {feature}, got {error}"),
        }
    }
}

#[test]
fn from_block_uses_the_default_semantic_dialect() {
    let block = Parser::default()
        .lua53()
        .parse("return '' .. 1.0")
        .expect("valid Lua 5.3");
    let mut session = Session::from_block(block).expect("the block must analyze");

    assert_eq!(session.dialect(), Dialect::Default);
    assert_eq!(
        session.model().expect("analysis").dialect(),
        Dialect::Default
    );

    session
        .apply_semantic(canonicalize::compute_expression)
        .expect("computing a constant expression cannot fail");
    assert_eq!(output(&session), "return '1'");
}

#[test]
fn from_block_with_dialect_records_dialect_for_an_existing_block() {
    let block = Parser::default()
        .parse("return '' .. 1.0")
        .expect("valid code");
    let mut session =
        Session::from_block_with_dialect(block, Dialect::Lua53).expect("the block must analyze");

    assert_eq!(session.dialect(), Dialect::Lua53);
    assert_eq!(session.model().expect("analysis").dialect(), Dialect::Lua53);

    session
        .apply_semantic(canonicalize::compute_expression)
        .expect("computing a constant expression cannot fail");
    assert_eq!(output(&session), "return '1.0'");
}

#[test]
fn refresh_reanalyzes_with_the_preserved_dialect() {
    let mut session = session_with("return '' .. 1.0", Dialect::Lua53);

    insert_marker(&mut session);
    assert_eq!(session.dialect(), Dialect::Lua53);
    assert_eq!(session.model().expect("analysis").dialect(), Dialect::Lua53);
    assert!(output(&session).contains("__dialect_marker"));

    session
        .apply_semantic(canonicalize::compute_expression)
        .expect("computing a constant expression cannot fail");
    let generated = output(&session);
    assert!(generated.contains("return '1.0'"), "{generated}");
}

#[test]
fn with_dialect_invalidates_the_cached_model() {
    let mut session = session_with("return '' .. 1.0", Dialect::Lua51);
    assert_eq!(session.model().expect("analysis").dialect(), Dialect::Lua51);

    session = session.with_dialect(Dialect::Lua53);
    assert_eq!(session.dialect(), Dialect::Lua53);
    assert_eq!(
        session.model().expect("re-analysis").dialect(),
        Dialect::Lua53
    );

    session
        .apply_semantic(canonicalize::compute_expression)
        .expect("computing a constant expression cannot fail");
    assert_eq!(output(&session), "return '1.0'");
}

#[test]
fn set_dialect_invalidates_the_cached_model() {
    let mut session = session_with("return '' .. 1.0", Dialect::Lua51);
    assert_eq!(session.model().expect("analysis").dialect(), Dialect::Lua51);

    session.set_dialect(Dialect::Lua53);
    assert_eq!(session.dialect(), Dialect::Lua53);
    assert_eq!(
        session.model().expect("re-analysis").dialect(),
        Dialect::Lua53
    );

    session
        .apply_semantic(canonicalize::compute_expression)
        .expect("computing a constant expression cannot fail");
    assert_eq!(output(&session), "return '1.0'");
}

#[test]
fn compute_expression_observes_the_preserved_dialect() {
    for dialect in ALL_DIALECTS {
        let mut session = session_with("return '' .. 1.0", dialect);
        session
            .apply_semantic(canonicalize::compute_expression)
            .expect("computing a constant expression cannot fail");

        let expected = match dialect {
            Dialect::Lua53 | Dialect::Lua54 => "return '1.0'",
            _ => "return '1'",
        };
        assert_eq!(output(&session), expected, "{dialect:?}");
    }
}

#[test]
fn remove_debug_profiling_observes_the_preserved_dialect() {
    for dialect in ALL_DIALECTS {
        let mut session = session_with("debug.profilebegin('tick')", dialect);
        let removed = session
            .apply_semantic(canonicalize::remove_debug_profiling)
            .expect("removing profiling calls cannot fail");

        let expected = if dialect == Dialect::Luau { 1 } else { 0 };
        assert_eq!(removed, expected, "{dialect:?}");

        let generated = output(&session);
        assert_eq!(
            generated.contains("profilebegin"),
            dialect != Dialect::Luau,
            "{dialect:?}: {generated}"
        );
    }
}
