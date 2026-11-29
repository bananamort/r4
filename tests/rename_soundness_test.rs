//! Soundness tests for targeted and whole-model variable renaming.
//!
//! These tests focus on the lifetime and environment boundaries that a
//! lexical-only conflict check cannot see: host globals, lexical `_ENV`, Luau
//! type-field namespaces, CFG-refined same-scope renames and captured closures.

use r4::generator::{LuaGenerator, ReadableLuaGenerator};
use r4::nodes::Block;
use r4::rules::canonicalize::{remove_assertions, remove_dead_stores, remove_unused_variables};
use r4::rules::desugar::remove_floor_division;
use r4::rules::rename_variables::{
    rename_symbol, rename_symbol_with_options, rename_variables, RenameOptions, RenameSymbolError,
};
use r4::rules::{NameGenerator, Session};
use r4::semantic::{EscapeAnalysis, SemanticAnalyzer, SemanticModel, SymbolId, SymbolKind};
use r4::Parser;

fn parse(code: &str) -> Block {
    Parser::default()
        .parse(code)
        .unwrap_or_else(|error| panic!("failed to parse `{code}`: {error}"))
}

fn analyze(code: &str) -> (Block, SemanticModel) {
    Parser::default()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("failed to analyze `{code}`: {error}"))
}

fn analyze_luau(code: &str) -> (Block, SemanticModel) {
    Parser::default()
        .luau()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("failed to analyze Luau `{code}`: {error}"))
}

fn analyze_block(block: &Block) -> SemanticModel {
    SemanticAnalyzer::new()
        .analyze(block)
        .unwrap_or_else(|error| panic!("failed to re-analyze renamed output: {error}"))
}

fn local_symbol(model: &SemanticModel, name: &str) -> SymbolId {
    model
        .symbols
        .iter()
        .find(|symbol| symbol.kind == SymbolKind::Local && symbol.name == name)
        .unwrap_or_else(|| panic!("no local symbol named `{name}`"))
        .id
}

fn generate(block: &Block) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

fn assert_renamed_code_reanalyzes(block: &Block) {
    let output = generate(block);
    let reparsed = parse(&output);
    analyze_block(&reparsed);
}

const SEQUENTIAL: &str = "local a = 1\nprint(a)\nlocal b = 2\nprint(b)";
const INITIALIZER: &str = "local a = 1\nlocal b = a\nprint(b)";
const DEAD_BEFORE_READ: &str = "local a = 1\nlocal b = 2\nprint(b)";
const READS_A: &str = "local a = 1\nlocal b = 2\nprint(a)";
const READS_BOTH: &str = "local a = 1\nlocal b = 2\nprint(a, b)";
const INITIALIZER_READS_BOTH: &str = "local a = 1\nlocal b = a\nprint(a, b)";
const INNER_OK: &str = "local a = 1\ndo\n    local b = 2\n    return b\nend";
const INNER_CONFLICT: &str = "local a = 1\ndo\n    local b = 2\n    return a\nend";
const LOOP_OK: &str =
    "local a = 1\nwhile condition do\n    local b = 2\n    print(b)\nend\nreturn a";
const LOOP_CONFLICT: &str =
    "local a = 1\nwhile condition do\n    local b = 2\n    print(a)\nend\nreturn 0";
const NESTED_OK: &str = "local function f()\n    local a = 1\n    print(a)\n    local b = 2\n    print(b)\nend\nreturn f";
const NESTED_CONFLICT: &str =
    "local function f()\n    local a = 1\n    local b = 2\n    print(a, b)\nend\nreturn f";
const CAPTURED: &str =
    "local a = 1\nlocal function read()\n    return a\nend\nlocal b = 2\nreturn read, b";
const SAME_STATEMENT: &str = "local a, b = 1, 2";
const SAME_STATEMENT_READS_B: &str = "local a, b = 1, 2\nreturn b";

#[test]
fn targeted_rename_reserves_unreferenced_host_globals_and_environment() {
    for reserved in ["print", "game", "_ENV"] {
        let (mut block, model) = analyze("local value = 1\nreturn value");
        let value = local_symbol(&model, "value");
        let original = block.clone();

        let error = rename_symbol(&mut block, &model, value, reserved)
            .expect_err("a reserved host name must not become a target");
        assert_eq!(error.code(), "rename/conflict");
        assert!(matches!(
            &error,
            RenameSymbolError::Conflict { name } if name == reserved
        ));
        assert_eq!(block, original, "a rejected rename must not mutate the AST");
    }

    let (mut block, model) = analyze("local value = 1\nreturn value");
    let value = local_symbol(&model, "value");
    let options = RenameOptions {
        reserved_names: vec!["custom_name".to_owned()],
    };
    let error = rename_symbol_with_options(&mut block, &model, value, "custom_name", &options)
        .expect_err("an explicitly reserved name must not become a target");
    assert_eq!(error.code(), "rename/conflict");
    assert!(matches!(
        error,
        RenameSymbolError::Conflict { name } if name == "custom_name"
    ));

    rename_symbol_with_options(&mut block, &model, value, "safe_name", &options)
        .expect("a non-reserved name remains usable");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn lexical_environment_is_protected_from_renaming_and_removal() {
    let (mut block, model) = analyze("local _ENV = {}\nlocal used = 1\nreturn used");
    let environment = local_symbol(&model, "_ENV");
    let original = block.clone();

    let error = rename_symbol(&mut block, &model, environment, "environment")
        .expect_err("_ENV cannot be renamed");
    assert_eq!(error.code(), "rename/conflict");
    assert!(matches!(
        error,
        RenameSymbolError::Conflict { name } if name == "_ENV"
    ));
    assert_eq!(block, original);

    let renamed = rename_variables(&mut block, &model).expect("other locals still rename");
    assert_eq!(renamed, 1);
    let output = generate(&block);
    assert!(output.contains("local _ENV"), "{output}");
    assert_renamed_code_reanalyzes(&block);

    let (mut block, model) = analyze("local _ENV = {}\nreturn 1");
    let removed = remove_unused_variables(&mut block, &model).expect("unused variable pass");
    assert_eq!(removed, 0, "a lexical environment is never an unused local");
    assert!(generate(&block).contains("local _ENV"));

    let (mut block, model) = analyze("local _ENV = {}\n_ENV = {}\nprint('x')");
    let removed = remove_dead_stores(&mut block, &model).expect("dead store pass");
    assert_eq!(removed, 0, "a global access implicitly reads `_ENV`");
    assert!(generate(&block).contains("_ENV ="));
}

#[test]
fn lexical_environment_opens_global_assumptions() {
    let (block, model) = analyze("local _ENV = {}\nreturn 1");
    let escape = EscapeAnalysis::analyze(&block, &model);
    assert!(
        escape.global_environment_is_open(),
        "a local `_ENV` changes every global access in its scope"
    );

    let (mut block, model) = analyze("local _ENV = {}\nassert(true)\nreturn 1");
    assert_eq!(
        remove_assertions(&mut block, &model),
        0,
        "assert must not be removed through a custom environment"
    );
    assert!(generate(&block).contains("assert"));

    let (mut block, model) = analyze("local _ENV = {}\nreturn value // 2");
    assert!(
        remove_floor_division(&mut block, &model).is_err(),
        "floor division must not assume the default `math` through a custom environment"
    );
}

#[test]
fn name_generator_reserves_the_environment_name() {
    let (_, model) = analyze("return 1");
    let mut generator = NameGenerator::new(&model);
    assert!(generator.is_reserved("_ENV"));

    let generated = generator
        .generate_with_prefix("_ENV")
        .expect("the prefix is a valid identifier");
    assert_ne!(generated, "_ENV");
    assert!(
        generator.is_reserved(&generated),
        "generated names are reserved"
    );
}

#[test]
fn type_field_namespaces_are_renamed_as_value_bindings() {
    let (mut block, model) =
        analyze_luau("local M = {}\nlocal value: M.Player = nil\nreturn M, value");
    let module = local_symbol(&model, "M");

    rename_symbol(&mut block, &model, module, "Namespace")
        .expect("the namespace is an ordinary value binding");
    let output = generate(&block);
    assert!(output.contains("Namespace.Player"), "{output}");
    assert!(!output.contains("M.Player"), "{output}");
    assert_renamed_code_reanalyzes(&block);

    let (mut block, model) =
        analyze_luau("local M = {}\nlocal value: M.Player = nil\nreturn M, value");
    rename_variables(&mut block, &model).expect("whole-model renaming must handle type fields");
    let output = generate(&block);
    assert!(!output.contains("M.Player"), "{output}");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn liveness_keeps_type_field_namespace_stores_alive() {
    let (mut block, model) = analyze_luau("local M\nM = {}\nlocal value: M.Player = nil\nreturn 0");
    let removed = remove_dead_stores(&mut block, &model).expect("dead store pass");
    assert_eq!(removed, 0, "the type field reads the namespace value");
    assert!(generate(&block).contains("M = {}"));

    let (mut block, model) = analyze_luau(
        "local M = {}\nlocal replacement = 1\nlocal value: M.Player = nil\nreturn M, replacement",
    );
    let replacement = local_symbol(&model, "replacement");
    let error = rename_symbol(&mut block, &model, replacement, "M")
        .expect_err("the type field keeps the target namespace live");
    assert_eq!(error.code(), "rename/conflict");
}

#[test]
fn same_scope_renames_use_cfg_liveness() {
    for (code, from, to) in [
        (SEQUENTIAL, "a", "b"),
        (SEQUENTIAL, "b", "a"),
        (INITIALIZER, "a", "b"),
        (INITIALIZER, "b", "a"),
        (DEAD_BEFORE_READ, "a", "b"),
        (DEAD_BEFORE_READ, "b", "a"),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("`{from} -> {to}` should be disjoint in `{code}`: {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }

    for (code, from, to) in [
        (READS_A, "a", "b"),
        (READS_A, "b", "a"),
        (INITIALIZER_READS_BOTH, "a", "b"),
        (INITIALIZER_READS_BOTH, "b", "a"),
        (READS_BOTH, "a", "b"),
        (READS_BOTH, "b", "a"),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("overlapping live ranges must conflict");
        assert_eq!(error.code(), "rename/conflict", "{code}: {from} -> {to}");
    }
}

#[test]
fn same_statement_declarations_always_conflict() {
    for (code, from, to) in [
        (SAME_STATEMENT, "a", "b"),
        (SAME_STATEMENT, "b", "a"),
        (SAME_STATEMENT_READS_B, "a", "b"),
        (SAME_STATEMENT_READS_B, "b", "a"),
    ] {
        let (mut block, model) = analyze(code);
        let original = block.clone();
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("same-statement declarations cannot be renamed onto each other");
        assert_eq!(error.code(), "rename/conflict", "{code}: {from} -> {to}");
        assert!(matches!(
            error,
            RenameSymbolError::Conflict { name } if name == to
        ));
        assert_eq!(block, original, "a rejected rename must not mutate the AST");
    }
}

#[test]
fn write_count_conflicts_remain_conservative() {
    for code in [
        // `a` is reassigned before `b` is declared. This could be refined with a
        // CFG order proof, but is intentionally rejected while the check stays
        // conservative.
        "local a = 1\na = 2\nprint(a)\nlocal b = 3\nreturn b",
        // This write happens after the shadowing declaration and must remain a
        // conflict.
        "local a = 1\nlocal b = 3\na = 2\nreturn b",
        // A loop write can execute after the shadowing declaration on the
        // back-edge.
        "local a = 1\nlocal b = 3\nwhile condition do\n    a = 2\nend\nreturn b",
    ] {
        let (mut block, model) = analyze(code);
        let a = local_symbol(&model, "a");
        let error = rename_symbol(&mut block, &model, a, "b")
            .expect_err("the conservative write-count check must reject this rename");
        assert_eq!(error.code(), "rename/conflict", "{code}");
    }
}

#[test]
fn descendant_and_ancestor_scopes_only_conflict_when_referenced() {
    for (code, from, to) in [
        (INNER_OK, "a", "b"),
        (INNER_OK, "b", "a"),
        (LOOP_OK, "a", "b"),
        (LOOP_OK, "b", "a"),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("`{from} -> {to}` should be non-interfering in `{code}`: {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }

    for (code, from, to) in [
        (INNER_CONFLICT, "a", "b"),
        (INNER_CONFLICT, "b", "a"),
        (LOOP_CONFLICT, "a", "b"),
        (LOOP_CONFLICT, "b", "a"),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("a shadowed reference must conflict");
        assert_eq!(error.code(), "rename/conflict", "{code}: {from} -> {to}");
    }
}

#[test]
fn nested_function_scopes_use_their_own_cfg() {
    // The enclosing chunk graph cannot see the function body's lifetimes, so a
    // targeted rename inside a nested function must build that function's CFG.
    let (mut block, model) = analyze(NESTED_OK);
    let a = local_symbol(&model, "a");
    rename_symbol(&mut block, &model, a, "b")
        .expect("disjoint locals in a nested function are allowed");
    assert_renamed_code_reanalyzes(&block);

    let (mut block, model) = analyze(NESTED_CONFLICT);
    let a = local_symbol(&model, "a");
    let error = rename_symbol(&mut block, &model, a, "b")
        .expect_err("overlapping locals in a nested function must conflict");
    assert_eq!(error.code(), "rename/conflict");
}

#[test]
fn nested_global_access_keeps_a_lexical_environment_alive() {
    let code = "local _ENV = {}\nlocal function read()\n    return print\nend\nreturn read";
    let (mut block, model) = analyze(code);
    let removed = remove_unused_variables(&mut block, &model).expect("unused variable pass");
    assert_eq!(removed, 0, "the nested global read keeps `_ENV` live");
    assert!(generate(&block).contains("local _ENV"));
}

#[test]
fn session_type_field_renaming_reanalyzes() {
    let mut session = Session::parse("local M = {}\nlocal value: M.Player = nil\nreturn M, value")
        .expect("the Luau session must analyze");
    let renamed = session
        .apply_semantic_result(rename_variables)
        .expect("the session rename must succeed");
    assert!(renamed > 0);
    let output = session.generate();
    assert!(!output.contains("M.Player"), "{output}");
    let reparsed = parse(&output);
    analyze_block(&reparsed);
}

#[test]
fn goto_and_loop_back_edges_keep_live_ranges_apart() {
    let block = Parser::default()
        .lua52()
        .parse(
            "local a = 1\nlocal b = 2\n::again::\nprint(a)\nb = b + 1\nif condition then goto again end\nprint(b)",
        )
        .expect("the Lua 5.2 loop must parse");
    let model = SemanticAnalyzer::new()
        .analyze(&block)
        .expect("the Lua 5.2 loop must analyze");
    let a = local_symbol(&model, "a");
    let mut target = block.clone();
    let error = rename_symbol(&mut target, &model, a, "b")
        .expect_err("`a` is live across the backward jump");
    assert_eq!(error.code(), "rename/conflict");

    let loop_code =
        "local a = 1\nlocal b = 0\nwhile condition do\n    print(a)\n    b = a\nend\nreturn b";
    let (mut loop_block, loop_model) = analyze(loop_code);
    let loop_a = local_symbol(&loop_model, "a");
    let error = rename_symbol(&mut loop_block, &loop_model, loop_a, "b")
        .expect_err("`a` is live across the loop back-edge");
    assert_eq!(error.code(), "rename/conflict");
}

#[test]
fn unreachable_same_scope_declarations_do_not_block_a_rename() {
    let (mut block, model) = analyze("local a = 1\ndo\n    return a\nend\nlocal b = 2");
    let a = local_symbol(&model, "a");
    rename_symbol(&mut block, &model, a, "b")
        .expect("the later declaration is unreachable and cannot conflict");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn function_expression_scopes_use_their_own_cfg() {
    let code = "local factory = function()\n    local a = 1\n    print(a)\n    local b = 2\n    print(b)\nend\nreturn factory";
    let (mut block, model) = analyze(code);
    let a = local_symbol(&model, "a");
    rename_symbol(&mut block, &model, a, "b")
        .expect("disjoint locals in a function expression are allowed");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn cfg_construction_failure_uses_the_conservative_check() {
    let (mut block, model) = analyze("local a = 1\nlocal b = 2\nreturn b");
    let a = local_symbol(&model, "a");
    block.clear_identity();

    let error = rename_symbol(&mut block, &model, a, "b")
        .expect_err("a missing CFG must fall back to the lexical conflict check");
    assert_eq!(error.code(), "rename/conflict");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn captured_symbols_fall_back_to_the_conservative_check() {
    let (mut block, model) = analyze(CAPTURED);
    let a = local_symbol(&model, "a");

    // `a` is captured, so an intra-procedural proof is not sufficient even
    // though its only direct read is before `b` is declared.
    let error = rename_symbol(&mut block, &model, a, "b")
        .expect_err("captured bindings use the conservative closure check");
    assert_eq!(error.code(), "rename/conflict");
}
