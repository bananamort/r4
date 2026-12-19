//! Soundness tests for targeted and whole-model variable renaming.
//!
//! These tests focus on the lifetime and environment boundaries that a
//! lexical-only conflict check cannot see: host globals, lexical `_ENV`, Luau
//! type-field namespaces, CFG-refined same-scope renames and captured closures.

use r4::generator::{LuaGenerator, ReadableLuaGenerator, TokenBasedLuaGenerator};
use r4::nodes::{Block, Identifier, Statement};
use r4::rules::canonicalize::{remove_assertions, remove_dead_stores, remove_unused_variables};
use r4::rules::desugar::remove_floor_division;
use r4::rules::rename::variables::{
    rename_symbol, rename_symbol_with_options, rename_variables, rename_variables_with_options,
    RenameError, RenameOptions, RenameSymbolError,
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
    kind_symbol(model, name, SymbolKind::Local)
}

fn kind_symbol(model: &SemanticModel, name: &str, kind: SymbolKind) -> SymbolId {
    model
        .symbols
        .iter()
        .find(|symbol| symbol.kind == kind && symbol.name == name)
        .unwrap_or_else(|| panic!("no {} symbol named `{name}`", kind.as_str()))
        .id
}

fn block_with_stale_function_base() -> (Block, SemanticModel) {
    let (mut block, model) = analyze(
        "local value = 1\nlocal t = {}\nfunction t.compute() return 1 end\nreturn value, t",
    );
    let function = block
        .iter_mut_statements()
        .find_map(|statement| match statement {
            Statement::Function(function) => Some(function),
            _ => None,
        })
        .expect("the function statement must exist");
    function
        .mutate_function_name()
        .set_name(Identifier::new("missing"));
    (block, model)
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

fn assert_luau_renamed_code_reanalyzes(block: &Block) {
    let output = generate(block);
    let reparsed = Parser::default()
        .luau()
        .parse(&output)
        .unwrap_or_else(|error| panic!("renamed Luau output does not parse: {error}\n{output}"));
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
fn targeted_rename_allows_unreferenced_host_globals_and_reserves_environment() {
    for allowed in ["print", "math", "game", "script"] {
        let (mut block, model) = analyze("local value = 1\nreturn value");
        let value = local_symbol(&model, "value");

        rename_symbol(&mut block, &model, value, allowed).unwrap_or_else(|error| {
            panic!("an unreferenced host global must be shadowable: {allowed}: {error}")
        });
        let output = generate(&block);
        assert!(output.contains(&format!("local {allowed}")), "{output}");
        assert_renamed_code_reanalyzes(&block);
    }

    for (code, name) in [
        ("local value = 1\nprint(value)", "print"),
        ("local value = 1\nreturn math.floor(value)", "math"),
        ("local value = 1\nreturn game", "game"),
    ] {
        let (mut block, model) = analyze(code);
        let value = local_symbol(&model, "value");
        let original = block.clone();

        let error = rename_symbol(&mut block, &model, value, name)
            .expect_err("a live host-global access must reject the shadow");
        assert_eq!(error.code(), "rename/conflict", "`{code}`");
        assert!(matches!(
            &error,
            RenameSymbolError::Conflict { name: conflict } if conflict == name
        ));
        assert_eq!(block, original, "a rejected rename must not mutate the AST");
    }

    let (mut block, model) = analyze("local value = 1\nreturn value");
    let value = local_symbol(&model, "value");
    let error = rename_symbol(&mut block, &model, value, "_ENV")
        .expect_err("`_ENV` remains reserved even when unreferenced");
    assert_eq!(error.code(), "rename/conflict");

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
fn host_global_shadowing_respects_lexical_closure_creation() {
    let (mut block, model) = analyze("local function log(msg) print(msg) end\nlocal a = 1\nlog(a)");
    let a = local_symbol(&model, "a");
    rename_symbol(&mut block, &model, a, "print")
        .expect("a closure created before `local a` keeps its global binding");
    assert_renamed_code_reanalyzes(&block);

    let (mut block, model) = analyze("local a = function() print(1) end\nreturn a");
    let a = local_symbol(&model, "a");
    rename_symbol(&mut block, &model, a, "print")
        .expect("a local is not in scope in its own initializer");
    assert_renamed_code_reanalyzes(&block);

    for code in [
        "local a = 1\nlocal function log() print(1) end\nreturn log",
        "local a = 1\ndo local function log() print(1) end end\nreturn a",
        "local a = 1\nif condition then local log = function() print(1) end return log end",
    ] {
        let (mut block, model) = analyze(code);
        let a = local_symbol(&model, "a");
        let error = rename_symbol(&mut block, &model, a, "print")
            .expect_err("a closure created after `local a` captures the shadowing local");
        assert_eq!(error.code(), "rename/conflict", "`{code}`");
    }

    let (mut block, model) = analyze("local function a() print(1) end\nreturn a");
    let a = local_symbol(&model, "a");
    let error = rename_symbol(&mut block, &model, a, "print")
        .expect_err("a local function is in scope inside its own body");
    assert_eq!(error.code(), "rename/conflict");
}

#[test]
fn parameter_and_iteration_shadowing_respects_closure_creation() {
    for code in [
        "local function f(value) local nested = function() print(1) end return nested end return f",
        "for i = 1, 2 do local nested = function() print(1) end end return 0",
    ] {
        let (mut block, model) = analyze(code);
        let symbol = model
            .symbols
            .iter()
            .find(|symbol| symbol.name == "value" || symbol.name == "i")
            .expect("the parameter or iteration variable must exist")
            .id;
        let error = rename_symbol(&mut block, &model, symbol, "print")
            .expect_err("the parameter or iteration binding is visible in the closure");
        assert_eq!(error.code(), "rename/conflict", "`{code}`");
    }
}

#[test]
fn sibling_function_bindings_never_conflict() {
    let code = "local function f() local obj = 1 return obj end\nlocal function g() local player = 2 return player end\nreturn f, g";
    let (mut block, model) = analyze(code);
    let obj = local_symbol(&model, "obj");

    rename_symbol(&mut block, &model, obj, "player")
        .expect("sibling function scopes cannot capture each other");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn cross_function_uses_before_the_inner_declaration_are_safe() {
    let code = "local obj = 1\nlocal function f()\n    local read = function() return obj end\n    local player = 2\n    return read(), player\nend\nreturn obj, f";
    let (mut block, model) = analyze(code);
    let obj = local_symbol(&model, "obj");
    rename_symbol(&mut block, &model, obj, "player")
        .expect("the closure is created before the inner local is visible");
    assert_renamed_code_reanalyzes(&block);

    let (mut block, model) = analyze(code);
    let player = local_symbol(&model, "player");
    rename_symbol(&mut block, &model, player, "obj")
        .expect("the outer local is captured before the inner local exists");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn whole_file_rename_preserves_tokens_and_reuses_short_names() {
    let code = "local first = 1 -- keep first\nprint(first)\nlocal second = 2 -- keep second\nprint(second)\nreturn 0";
    let (mut block, model) = Parser::default()
        .preserve_tokens()
        .parse_analyzed(code)
        .expect("the token-preserving program must analyze");

    rename_variables(&mut block, &model).expect("whole-file renaming must succeed with tokens");

    let mut generator = TokenBasedLuaGenerator::new(code);
    generator.write_block(&block);
    let output = generator.into_string();
    assert!(output.contains("-- keep first"), "unexpected: {output}");
    assert!(output.contains("-- keep second"), "unexpected: {output}");
    assert_eq!(
        output.matches("local a").count(),
        2,
        "sequential locals should reuse `a`: {output}"
    );
    analyze_block(&parse(&output));
}

#[test]
fn cross_function_locals_only_conflict_when_the_other_binding_is_used() {
    let code = "local obj = 1\nlocal function f(player) return player end\nreturn obj, f";
    let (mut block, model) = analyze(code);
    let obj = local_symbol(&model, "obj");
    rename_symbol(&mut block, &model, obj, "player")
        .expect("the nested parameter never reads the unrelated outer local");
    assert_renamed_code_reanalyzes(&block);

    let (mut block, model) = analyze(code);
    let player = kind_symbol(&model, "player", SymbolKind::Parameter);
    rename_symbol(&mut block, &model, player, "obj")
        .expect("the outer local is never used inside the nested function");
    assert_renamed_code_reanalyzes(&block);

    for code in [
        "local obj = 1\nlocal function f(player) return obj end\nreturn obj, f",
        "local obj = 1\nlocal function f(player) obj = 2 return player end\nreturn obj, f",
        "local obj = 1\nlocal function f(player) return function() return obj end end\nreturn obj, f",
    ] {
        let (mut block, model) = analyze(code);
        let obj = local_symbol(&model, "obj");
        let player = kind_symbol(&model, "player", SymbolKind::Parameter);
        let original = block.clone();

        let error = rename_symbol(&mut block, &model, obj, "player")
            .expect_err("the nested binding observes the outer local");
        assert_eq!(error.code(), "rename/conflict", "`{code}`");
        assert_eq!(block, original);

        let error = rename_symbol(&mut block, &model, player, "obj")
            .expect_err("the outer binding is used inside the nested function");
        assert_eq!(error.code(), "rename/conflict", "`{code}`");
        assert_eq!(block, original);
    }
}

#[test]
fn implicit_self_targets_use_the_same_cfg_proof() {
    let (mut block, model) =
        analyze("local t = {}\nfunction t:m()\n    local b = self\n    local a = 1\n    return a, b\nend\nreturn t");
    let a = local_symbol(&model, "a");
    rename_symbol(&mut block, &model, a, "self")
        .expect("`self` is no longer live when `a` is declared");
    assert_renamed_code_reanalyzes(&block);

    let (mut block, model) =
        analyze("local t = {}\nfunction t:m()\n    local a = 1\n    return a, self\nend\nreturn t");
    let a = local_symbol(&model, "a");
    let error = rename_symbol(&mut block, &model, a, "self")
        .expect_err("a live `self` read after the local declaration must conflict");
    assert_eq!(error.code(), "rename/conflict");

    let (mut block, model) =
        analyze("local t = {}\nfunction t:a()\n    local value = 1\n    return value\nend\nfunction t:b()\n    return self\nend\nreturn t");
    let value = local_symbol(&model, "value");
    rename_symbol(&mut block, &model, value, "self")
        .expect("an unrelated method's `self` does not conflict");
    assert_renamed_code_reanalyzes(&block);

    let (block, model) = analyze("local t = {}\nfunction t:m() return self end\nreturn t");
    let receiver = model
        .symbols
        .iter()
        .find(|symbol| symbol.is_implicit())
        .expect("the method receiver is implicit")
        .id;
    let mut block = block;
    let error = rename_symbol(&mut block, &model, receiver, "receiver")
        .expect_err("direct renames of implicit `self` remain forbidden");
    assert_eq!(error.code(), "rename/implicit-symbol");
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
        .expect("the reserved environment prefix receives a suffix");
    assert_eq!(generated, "_ENV1");
    assert!(
        generator.is_reserved(&generated),
        "generated names are reserved"
    );
}

#[test]
fn name_generator_rejects_all_invalid_binding_prefixes() {
    let (_, model) = analyze("return 1");
    let mut generator = NameGenerator::new(&model);

    for name in ["local", "goto", "read", "write", "typeof"] {
        assert!(
            generator.is_reserved(name),
            "`{name}` can never be generated as a binding"
        );
        let error = generator
            .generate_with_prefix(name)
            .expect_err("an invalid binding name cannot form a prefix");
        assert_eq!(error.code(), "name-generator/invalid-prefix");
        assert_eq!(error.prefix(), name);
    }
}

#[test]
fn contextual_keywords_are_rejected_as_binding_targets() {
    for keyword in ["read", "write", "typeof"] {
        let (mut block, model) = analyze("local value = 1\nreturn value");
        let value = local_symbol(&model, "value");
        let original = block.clone();

        let error = rename_symbol(&mut block, &model, value, keyword)
            .expect_err("a contextual keyword cannot name a binding");
        assert_eq!(
            error,
            RenameSymbolError::UnsupportedIdentifier {
                name: keyword.to_owned()
            }
        );
        assert_eq!(block, original, "a rejected rename must not mutate the AST");
    }
}

#[test]
fn stale_function_name_bases_are_rejected_before_mutation() {
    let (mut block, model) = block_with_stale_function_base();
    let original = block.clone();

    let error = rename_variables(&mut block, &model)
        .expect_err("the unbound function-name base must be rejected");
    assert_eq!(
        error,
        RenameError::UnresolvedIdentifier {
            name: "missing".to_owned()
        }
    );
    assert_eq!(block, original, "validation must fail before mutation");

    let (mut block, model) = block_with_stale_function_base();
    let value = local_symbol(&model, "value");
    let original = block.clone();

    let error = rename_symbol(&mut block, &model, value, "renamed")
        .expect_err("targeted renames must reject the unbound function-name base");
    assert_eq!(
        error,
        RenameSymbolError::UnresolvedIdentifier {
            name: "missing".to_owned()
        }
    );
    assert_eq!(
        block, original,
        "targeted validation must fail before mutation"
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
fn whole_file_rename_can_shadow_an_unreferenced_builtin() {
    let (_, empty_model) = analyze("return 1");
    let mut generator = NameGenerator::new(&empty_model);
    let mut reserved = Vec::new();
    loop {
        let name = generator.generate();
        if name == "io" {
            break;
        }
        reserved.push(name);
    }

    let (mut block, model) = analyze("local value = 1\nreturn value");
    let options = RenameOptions {
        reserved_names: reserved,
    };
    rename_variables_with_options(&mut block, &model, &options)
        .expect("the unused `io` global may be shadowed");

    let output = generate(&block);
    assert!(output.contains("local io"), "unexpected: {output}");
    assert_renamed_code_reanalyzes(&block);

    let (mut block, model) = analyze("local value = 1\nreturn io");
    rename_variables_with_options(&mut block, &model, &options)
        .expect("a conflicting `io` global must force the next name");
    let output = generate(&block);
    assert!(!output.contains("local io"), "unexpected: {output}");
    assert!(output.contains("return io"), "unexpected: {output}");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn whole_file_rename_reuses_cached_regions_across_nested_functions() {
    let code = r#"
        local outer = 1
        local function first(argument)
            local inner = outer + argument
            local function nested()
                return inner + outer
            end
            return nested
        end
        local function second(value)
            local other = value + outer
            return other
        end
        return first, second, outer
    "#;
    let (mut block, model) = analyze(code);

    let renamed = rename_variables(&mut block, &model).expect("whole-file renaming must succeed");
    assert_eq!(renamed, 8);

    let output = generate(&block);
    assert_renamed_code_reanalyzes(&block);
    assert!(!output.contains("outer"), "unexpected: {output}");
    assert!(!output.contains("argument"), "unexpected: {output}");
    assert!(!output.contains("inner"), "unexpected: {output}");
}

#[test]
fn whole_file_rename_missing_identity_uses_conservative_fallback() {
    let code = "local first = 1\nprint(first)\nlocal second = 2\nprint(second)\nreturn 0";
    let (mut block, model) = analyze(code);
    block.clear_identity();

    rename_variables(&mut block, &model)
        .expect("identity loss must still produce a conservative plan");

    let output = generate(&block);
    assert_renamed_code_reanalyzes(&block);
    assert_eq!(
        output.matches("local a").count(),
        1,
        "the first local uses `a`: {output}"
    );
    assert_eq!(
        output.matches("local b").count(),
        1,
        "missing CFG identity must conservatively avoid reusing `a`: {output}"
    );
}

#[test]
fn whole_file_rename_reuses_short_names_across_disjoint_lifetimes() {
    let code = r#"
        local first = 1
        print(first)
        local second = 2
        print(second)
        do local third = 3; print(third) end
        do local fourth = 4; print(fourth) end
        return 0
    "#;
    let (mut block, model) = analyze(code);

    rename_variables(&mut block, &model).expect("whole-file renaming must succeed");

    let output = generate(&block);
    assert_eq!(
        output.matches("local a").count(),
        4,
        "sequential and sibling locals should all reuse `a`: {output}"
    );
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn whole_file_rename_reuses_short_names_in_sibling_functions() {
    let code = r#"
        local function first()
            local value = 1
            return value
        end
        local function second()
            local other = 2
            return other
        end
        return first, second
    "#;
    let (mut block, model) = analyze(code);

    rename_variables(&mut block, &model).expect("whole-file renaming must succeed");

    let output = generate(&block);
    assert_eq!(
        output.matches("local a").count(),
        2,
        "both sibling function locals should reuse `a`: {output}"
    );
    assert_renamed_code_reanalyzes(&block);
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
    // A write that is entirely before the shadowing declaration does not keep
    // the old binding alive, in either direction.
    let pre_shadow = "local a = 1\na = 2\nprint(a)\nlocal b = 3\nreturn b";
    for (from, to) in [("a", "b"), ("b", "a")] {
        let (mut block, model) = analyze(pre_shadow);
        let symbol = local_symbol(&model, from);
        rename_symbol(&mut block, &model, symbol, to)
            .unwrap_or_else(|error| panic!("`{from} -> {to}` is before the shadow point: {error}"));
        assert_renamed_code_reanalyzes(&block);
    }

    for code in [
        "local a = 1\nlocal b = 3\na = 2\nreturn b",
        "local a = 1\nlocal b = 3\nwhile condition do\n    a = 2\nend\nreturn b",
    ] {
        let (mut block, model) = analyze(code);
        let a = local_symbol(&model, "a");
        let error = rename_symbol(&mut block, &model, a, "b")
            .expect_err("a reachable post-shadow write must reject the rename");
        assert_eq!(error.code(), "rename/conflict", "{code}");
    }

    let block = Parser::default()
        .lua52()
        .parse(
            "local a = 1\nlocal b = 2\n::again::\na = 3\nif condition then goto again end\nreturn b",
        )
        .expect("the Lua 5.2 goto must parse");
    let model = SemanticAnalyzer::new()
        .analyze(&block)
        .expect("the Lua 5.2 goto must analyze");
    let a = local_symbol(&model, "a");
    let mut block = block;
    let error = rename_symbol(&mut block, &model, a, "b")
        .expect_err("a write on a goto back-edge must reject the rename");
    assert_eq!(error.code(), "rename/conflict");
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
        .expect_err("a missing CFG must fall back to the conservative conflict check");
    assert_eq!(error.code(), "rename/conflict");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn escaping_captured_symbols_still_conflict() {
    // `read` escapes on both sides of the shadow point, so neither direction
    // can bound its lifetime even though its direct read is before `b`.
    for (from, to) in [("a", "b"), ("b", "a")] {
        let (mut block, model) = analyze(CAPTURED);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("an escaping capture keeps the conservative conflict");
        assert_eq!(error.code(), "rename/conflict", "{from} -> {to}");
    }
}

#[test]
fn parameters_use_cfg_liveness_and_reachable_writes() {
    for (code, from, to, kind) in [
        (
            "local function f(a) print(a) local b = 2 return b end return f",
            "a",
            "b",
            SymbolKind::Parameter,
        ),
        (
            "local function f(a) print(a) local b = 2 return b end return f",
            "b",
            "a",
            SymbolKind::Local,
        ),
        (
            "local function f(a) local b = a + 1 return b end return f",
            "a",
            "b",
            SymbolKind::Parameter,
        ),
        (
            "local function f(a) local b = a + 1 return b end return f",
            "b",
            "a",
            SymbolKind::Local,
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = kind_symbol(&model, from, kind);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("`{from} -> {to}` should not extend the parameter's lifetime: {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }

    for (code, from, to, kind) in [
        (
            "local function f(a) local b = 2 return a, b end return f",
            "a",
            "b",
            SymbolKind::Parameter,
        ),
        (
            "local function f(a) local b = 2 return a, b end return f",
            "b",
            "a",
            SymbolKind::Local,
        ),
        (
            "local function f(a, b) return 0 end return f",
            "a",
            "b",
            SymbolKind::Parameter,
        ),
        (
            "local function f(a, b) return 0 end return f",
            "b",
            "a",
            SymbolKind::Parameter,
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = kind_symbol(&model, from, kind);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("a simultaneous or later parameter conflict must reject the rename");
        assert_eq!(error.code(), "rename/conflict", "{code}: {from} -> {to}");
    }

    let (mut block, model) =
        analyze_luau("local function f(a: number) local b: number = a + 1 return b end return f");
    let a = kind_symbol(&model, "a", SymbolKind::Parameter);
    rename_symbol(&mut block, &model, a, "b").expect("typed parameters use the same proof");
    assert_luau_renamed_code_reanalyzes(&block);
}

#[test]
fn iteration_variables_use_cfg_liveness_and_reachable_writes() {
    for (code, from, to, kind) in [
        (
            "for i = 1, 10 do print(i) local b = 2 return b end",
            "i",
            "b",
            SymbolKind::Iteration,
        ),
        (
            "for i = 1, 10 do print(i) local b = 2 return b end",
            "b",
            "i",
            SymbolKind::Local,
        ),
        (
            "for i = 1, 10 do local b = i + 1 return b end",
            "i",
            "b",
            SymbolKind::Iteration,
        ),
        (
            "for i = 1, 10 do local b = i + 1 return b end",
            "b",
            "i",
            SymbolKind::Local,
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = kind_symbol(&model, from, kind);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("`{from} -> {to}` is disjoint from the iteration binding: {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }

    for (code, from, to, kind) in [
        (
            "for i = 1, 10 do local b = 2 print(i) end",
            "i",
            "b",
            SymbolKind::Iteration,
        ),
        (
            "for i = 1, 10 do local b = 2 print(i) end",
            "b",
            "i",
            SymbolKind::Local,
        ),
        (
            "for k, v in pairs(t) do local b = 2 print(b) end",
            "k",
            "v",
            SymbolKind::Iteration,
        ),
        (
            "for k, v in pairs(t) do local b = 2 print(b) end",
            "v",
            "k",
            SymbolKind::Iteration,
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = kind_symbol(&model, from, kind);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("live or simultaneous iteration variables must conflict");
        assert_eq!(error.code(), "rename/conflict", "{code}: {from} -> {to}");
    }

    let (mut block, model) =
        analyze_luau("for i: number = 1, 10 do local b: number = i + 1 return b end");
    let i = kind_symbol(&model, "i", SymbolKind::Iteration);
    rename_symbol(&mut block, &model, i, "b")
        .expect("typed iteration variables use the same proof");
    assert_luau_renamed_code_reanalyzes(&block);
}

#[test]
fn a_later_captured_binding_does_not_extend_an_earlier_lifetime() {
    let code =
        "local a = 1\nprint(a)\nlocal b = 2\nlocal function read() return b end\nreturn read, b";
    let (mut block, model) = analyze(code);
    let a = local_symbol(&model, "a");
    rename_symbol(&mut block, &model, a, "b")
        .expect("capturing the later binding does not keep the earlier one live");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn captures_in_an_unrelated_sibling_block_do_not_block() {
    let code = "local a = 1\ndo\n    local function read() return a end\n    read()\nend\ndo\n    local b = 2\n    print(b)\nend\nreturn a";
    for (from, to, kind) in [("a", "b", SymbolKind::Local), ("b", "a", SymbolKind::Local)] {
        let (mut block, model) = analyze(code);
        let symbol = kind_symbol(&model, from, kind);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("unrelated sibling captures must not conflict ({from} -> {to}): {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }
}

#[test]
fn confined_helper_closures_and_immediate_iifes_are_allowed() {
    let code = "local a = 1\nlocal function helper() return a end\nlocal h2 = helper\nlocal before = (function() return a end)()\nlocal result = h2()\nlocal b = 2\nreturn before, result, b";
    for (from, to, kind) in [("a", "b", SymbolKind::Local), ("b", "a", SymbolKind::Local)] {
        let (mut block, model) = analyze(code);
        let symbol = kind_symbol(&model, from, kind);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("confined invocations before the shadow point are safe: {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }
}

#[test]
fn escaping_or_late_closure_uses_still_conflict() {
    for (code, from, to) in [
        // A table-stored closure can run through an unknown target.
        (
            "local a = 1\nlocal t = { read = function() return a end }\nlocal b = 2\nreturn t, b",
            "a",
            "b",
        ),
        (
            "local a = 1\nlocal t = { read = function() return a end }\nlocal b = 2\nreturn t, b",
            "b",
            "a",
        ),
        // Passing the closure as an argument hands it to unknown code.
        (
            "local a = 1\nconsume(function() return a end)\nlocal b = 2\nreturn b",
            "a",
            "b",
        ),
        (
            "local a = 1\nconsume(function() return a end)\nlocal b = 2\nreturn b",
            "b",
            "a",
        ),
        // A confined invocation after the shadowing declaration is still a
        // post-shadow use of the earlier binding.
        (
            "local a = 1\nlocal function helper() return a end\nlocal b = 2\nhelper()\nreturn b",
            "a",
            "b",
        ),
        (
            "local a = 1\nlocal function helper() return a end\nlocal b = 2\nhelper()\nreturn b",
            "b",
            "a",
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("escaping or post-shadow closure use must conflict");
        assert_eq!(error.code(), "rename/conflict", "{code}");
    }

    // A closure definition after the shadowing declaration changes the binding
    // it captures in either rename direction.
    let code = "local a = 1\nlocal b = 2\nlocal function helper() return a end\nlocal result = helper()\nreturn result, b";
    for (from, to) in [("a", "b"), ("b", "a")] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("a closure defined after the shadow point must conflict");
        assert_eq!(error.code(), "rename/conflict", "{from} -> {to}");
    }
}

#[test]
fn ancestor_and_descendant_uses_are_ordered_by_the_cfg() {
    for (code, from, to) in [
        ("local b = 10\ndo local a = b; print(a) end", "a", "b"),
        ("local b = 10\ndo local a = b; print(a) end", "b", "a"),
        (
            "local a = 1\ndo print(a); local b = 2; print(b) end",
            "a",
            "b",
        ),
        (
            "local a = 1\ndo print(a); local b = 2; print(b) end",
            "b",
            "a",
        ),
        (
            "local a = 1\nwhile condition do print(a); local b = 2; print(b) end\nreturn 0",
            "a",
            "b",
        ),
        (
            "local a = 1\nwhile condition do print(a); local b = 2; print(b) end\nreturn 0",
            "b",
            "a",
        ),
        (
            "local a = 1\nrepeat print(a); local b = 2 until b",
            "a",
            "b",
        ),
        (
            "local a = 1\nrepeat print(a); local b = 2 until b",
            "b",
            "a",
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("a use before the inner declaration is safe ({from} -> {to}): {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }

    for (code, from, to) in [
        ("local a = 1\ndo local b = 2; print(a) end", "a", "b"),
        ("local a = 1\ndo local b = 2; print(a) end", "b", "a"),
        (
            "local a = 1\nif condition then local b = 2; print(a) end\nreturn 0",
            "a",
            "b",
        ),
        (
            "local a = 1\nif condition then local b = 2; print(a) end\nreturn 0",
            "b",
            "a",
        ),
        (
            "local a = 1\nrepeat local b = 2; print(b) until a",
            "a",
            "b",
        ),
        (
            "local a = 1\nrepeat local b = 2; print(b) until a",
            "b",
            "a",
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("a reachable post-declaration use must conflict");
        assert_eq!(error.code(), "rename/conflict", "{code}: {from} -> {to}");
    }

    let (mut block, model) =
        analyze("local a = 1\ndo\n    return a\nend\ndo\n    local b = 2\n    print(a)\nend");
    let a = local_symbol(&model, "a");
    rename_symbol(&mut block, &model, a, "b")
        .expect("an unreachable inner declaration cannot shadow the outer binding");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn custom_globals_only_conflict_where_the_shadow_is_visible() {
    for (code, from, to) in [
        (
            "do local a = 1; print(a) end\ncustomGlobal()",
            "a",
            "customGlobal",
        ),
        (
            "customGlobal()\ndo local a = 1; print(a) end",
            "a",
            "customGlobal",
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("a global use outside the local's scope is safe: {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }

    for (code, from, to) in [
        ("local a = 1\ncustomGlobal()", "a", "customGlobal"),
        ("do local a = 1; customGlobal() end", "a", "customGlobal"),
        (
            "do\n    local a = 1\n    local function read() return customGlobal end\n    print(a)\nend",
            "a",
            "customGlobal",
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("a visible custom global use must conflict");
        assert_eq!(error.code(), "rename/conflict", "{code}");
    }

    let (mut block, model) = analyze("do local a = 1; print(a) end\nreturn 0");
    let a = local_symbol(&model, "a");
    let error = rename_symbol(&mut block, &model, a, "_ENV").expect_err("`_ENV` stays blocked");
    assert_eq!(error.code(), "rename/conflict");
}

#[test]
fn closure_proofs_walk_all_statement_forms() {
    let code = "local a = 1\nlocal function helper()\n    local function nested() return 1 end\n    nested()\n    if (function() return a end)() then\n        local x = a\n        x = a\n        x = x + a\n    elseif a then\n        print(a)\n    else\n        print(a)\n    end\n    for i = (function() return 1 end)(), 2, 1 do\n        print(i + a)\n    end\n    for k, v in pairs({ a }) do\n        print(k, v)\n    end\n    while (function() return a end)() do\n        break\n    end\n    repeat\n        print(a)\n    until true\n    return a\nend\nlocal alias\nalias = helper\nlocal result = alias()\nlocal parenthesized = (helper)()\nhelper{}\nobj.field = a\nobj[a] = a\nlocal table_value = { nested = a }\nlocal b = 2\nreturn result, parenthesized, b, table_value";
    let (mut block, model) = analyze(code);
    let a = local_symbol(&model, "a");
    rename_symbol(&mut block, &model, a, "b")
        .expect("confined helper invocations before the shadow point are safe");
    assert_renamed_code_reanalyzes(&block);
}

#[test]
fn nested_escaping_closures_conflict() {
    for code in [
        "local a = 1\nlocal leaked = (function() return function() return a end end)()\nlocal b = 2\nreturn leaked, b",
        "local a = 1\nlocal b = 2\nlocal holder = { read = function() return a end }\nreturn holder, b",
    ] {
        for (from, to) in [("a", "b"), ("b", "a")] {
            let (mut block, model) = analyze(code);
            let symbol = local_symbol(&model, from);
            let error = rename_symbol(&mut block, &model, symbol, to)
                .expect_err("an escaping nested closure must reject the rename");
            assert_eq!(error.code(), "rename/conflict", "{from} -> {to}");
        }
    }
}

#[test]
fn a_closure_inside_the_later_declaration_conflicts() {
    let code = "local a = 1\nlocal b = function() return a end\nreturn b()";
    for (from, to) in [("a", "b"), ("b", "a")] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("the closure is created inside the shadowing declaration statement");
        assert_eq!(error.code(), "rename/conflict", "{from} -> {to}");
    }
}

#[test]
fn confined_calls_in_conditions_are_ordered_by_the_cfg() {
    let code = "local a = 1\nlocal function helper() return a end\nif helper() then print(a) end\nwhile helper() do break end\nlocal b = 2\nreturn b";
    for (from, to) in [("a", "b"), ("b", "a")] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("condition calls before the shadow point are safe ({from} -> {to}): {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }

    let code = "local a = 1\nlocal function helper() return a end\nlocal b = 2\nif helper() then print(b) end\nreturn b";
    for (from, to) in [("a", "b"), ("b", "a")] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("a condition call after the shadow point must conflict");
        assert_eq!(error.code(), "rename/conflict", "{from} -> {to}");
    }
}

#[test]
fn confined_recursive_helpers_remain_allowed() {
    let code = "local a = 1\nlocal function helper(n)\n    if n then return helper(n - 1) end\n    return a\nend\nlocal result = helper(3)\nlocal b = 2\nreturn result, b";
    for (from, to) in [("a", "b"), ("b", "a")] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("a confined recursive helper is safe ({from} -> {to}): {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }
}

#[test]
fn escaping_captures_outside_the_shadow_scope_do_not_block() {
    let code = "local a = 1\nlocal escaped\ndo\n    local function read() return a end\n    escaped = read\nend\ndo\n    local b = 2\n    print(b)\nend\nreturn escaped";
    for (from, to) in [("a", "b"), ("b", "a")] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("a capture outside the target scope is unrelated ({from} -> {to}): {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }
}

#[test]
fn captured_outer_reads_inside_later_inner_scope_conflict() {
    let code = "local a = 1\nlocal function read() return a end\ndo\n    local b = 2\n    read()\n    print(b)\nend";
    for (from, to) in [("a", "b"), ("b", "a")] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("a captured outer read after the inner declaration must conflict");
        assert_eq!(error.code(), "rename/conflict", "{from} -> {to}");
    }
}

#[test]
fn read_only_global_aliases_allow_their_own_global_name_when_stable() {
    for (code, from, to) in [
        (
            "local b = script\nrepeat wait(0) until script and script.Parent\nlocal c = b.Parent\nreturn c",
            "b",
            "script",
        ),
        (
            "local h = workspace\nreturn workspace, h",
            "h",
            "workspace",
        ),
        ("local b = next\nreturn next(t), b(t)", "b", "next"),
        (
            "local b = script\nlocal function read() return script end\nreturn b, read",
            "b",
            "script",
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        rename_symbol(&mut block, &model, symbol, to).unwrap_or_else(|error| {
            panic!("immutable stable global alias must rename ({from} -> {to}): {error}")
        });
        assert_renamed_code_reanalyzes(&block);
    }

    for (code, from, to) in [
        (
            "local b = script\nb = other\nreturn script, b",
            "b",
            "script",
        ),
        (
            "local b = script\nscript = other\nreturn script, b",
            "b",
            "script",
        ),
        (
            "local _ENV = env\nlocal b = script\nreturn script, b",
            "b",
            "script",
        ),
        (
            "local b = require(\"gears.table\")\ntable.insert(t, 1)\nreturn b",
            "b",
            "table",
        ),
        (
            "local oldError = error\nlocal function error(m) oldError(m) end\nreturn error",
            "oldError",
            "error",
        ),
        (
            "local script = 123\nlocal b = script\nreturn script, b",
            "b",
            "script",
        ),
    ] {
        let (mut block, model) = analyze(code);
        let symbol = local_symbol(&model, from);
        let error = rename_symbol(&mut block, &model, symbol, to)
            .expect_err("unsafe global alias or shadow must still conflict");
        assert_eq!(error.code(), "rename/conflict", "`{code}`");
    }
}
