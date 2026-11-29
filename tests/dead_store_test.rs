//! Tests for dead-store removal and its typed errors.

use r4::cfg::analysis::LivenessError;
use r4::cfg::{CfgError, CfgErrorKind};
use r4::rules::canonicalize::{remove_dead_stores, DeadStoreError};
use r4::Parser;

#[test]
fn dead_store_errors_render() {
    for error in [
        DeadStoreError::Cfg(CfgError {
            kind: CfgErrorKind::BreakOutsideLoop,
            line: None,
        }),
        DeadStoreError::Liveness(LivenessError::UnresolvedIdentifier {
            name: "x".to_owned(),
            line: Some(1),
        }),
    ] {
        assert!(!error.to_string().is_empty());
    }
}

#[test]
fn removes_dead_stores() {
    for code in [
        "local x = 1\nreturn 2",
        "local x = 1\nx = 2\nreturn x",
        "local x\ndo x = 1 end\nreturn 2",
        "local x = 1\nif x then x = 2 end\nreturn x",
    ] {
        let (mut block, model) = Parser::default()
            .parse_analyzed(code)
            .unwrap_or_else(|error| panic!("`{code}`: {error}"));
        let _ = remove_dead_stores(&mut block, &model)
            .unwrap_or_else(|error| panic!("`{code}`: {error}"));
    }
}

#[test]
fn fixed_point_canonicalization_removes_typescript_to_lua_helpers() {
    use r4::generator::{LuaGenerator, ReadableLuaGenerator};
    use r4::rules::canonicalize::{
        remove_dead_table_stores, remove_empty_do, remove_unused_variables,
    };
    use r4::semantic::SemanticAnalyzer;

    fn render(block: &r4::nodes::Block) -> String {
        let mut generator = ReadableLuaGenerator::default();
        generator.write_block(block);
        generator.into_string()
    }

    let mut block = Parser::default()
        .parse(
            r#"
            local Unused

            do
                local function helper(x)
                    return x + 1
                end
                function Unused(a)
                    return helper(a)
                end
            end

            local function Unused2(a)
                return a * 2
            end

            print("hi")
            "#,
        )
        .expect("the TypeScriptToLua pattern parses");

    for _ in 0..4 {
        let model = SemanticAnalyzer::new().analyze(&block).expect("analysis");
        let removed_functions =
            remove_dead_stores(&mut block, &model).expect("dead function stores must be removable");
        remove_empty_do(&mut block, &model);

        let model = SemanticAnalyzer::new().analyze(&block).expect("analysis");
        let removed_variables = remove_unused_variables(&mut block, &model)
            .expect("unused variables must be removable");
        remove_empty_do(&mut block, &model);

        if removed_functions == 0 && removed_variables == 0 {
            break;
        }
    }

    let output = render(&block);
    assert!(!output.contains("Unused"), "unexpected: {output}");
    assert!(!output.contains("helper"), "unexpected: {output}");
    assert!(!output.contains("Unused2"), "unexpected: {output}");
    assert!(
        !output.contains("do"),
        "the empty do block must be removed: {output}"
    );
    assert!(
        output.contains("print(") && output.contains("hi"),
        "unexpected: {output}"
    );
    Parser::default()
        .parse(&output)
        .unwrap_or_else(|error| panic!("fixed-point output does not parse: {error}"));

    let (mut guarded, guarded_model) = Parser::default()
        .parse_analyzed("local a = true\nfunction a() end\nreturn 0")
        .expect("the sequential function write parses");
    assert_eq!(
        remove_unused_variables(&mut guarded, &guarded_model).expect("unused local removal"),
        0,
        "the later function write must keep the local declaration"
    );
    assert!(render(&guarded).contains("local a"));

    let (mut block, model) = Parser::default()
        .parse_analyzed("local a = true\nfunction a() end\nreturn 0")
        .expect("the sequential function write parses");
    assert_eq!(
        remove_dead_stores(&mut block, &model).expect("dead function removal"),
        1
    );
    let model = SemanticAnalyzer::new().analyze(&block).expect("analysis");
    assert_eq!(
        remove_unused_variables(&mut block, &model).expect("unused local removal"),
        1
    );
    let output = render(&block);
    assert_eq!(output.trim(), "return 0");

    let (mut block, model) = Parser::default()
        .parse_analyzed("local a = {}\nfunction a.foo() end\nfunction a:bar() end\nreturn 0")
        .expect("dead table functions parse");
    assert_eq!(remove_dead_table_stores(&mut block, &model), 2);
    let model = SemanticAnalyzer::new().analyze(&block).expect("analysis");
    assert_eq!(
        remove_unused_variables(&mut block, &model).expect("unused table removal"),
        1
    );
    let output = render(&block);
    assert_eq!(output.trim(), "return 0");
}
#[test]
fn removes_dead_stores_inside_nested_functions() {
    use r4::generator::{LuaGenerator, ReadableLuaGenerator};

    for code in [
        "local function f()\n    local x\n    x = 1\n    x = 2\n    return x\nend\nreturn f",
        "local f = function()\n    local x\n    x = 1\n    x = 2\n    return x\nend\nreturn f",
    ] {
        let (mut block, model) = Parser::default()
            .parse_analyzed(code)
            .unwrap_or_else(|error| panic!("`{code}`: {error}"));
        let removed = remove_dead_stores(&mut block, &model)
            .unwrap_or_else(|error| panic!("`{code}`: {error}"));
        assert!(removed >= 1, "`{code}` was not optimized");

        let mut generator = ReadableLuaGenerator::default();
        generator.write_block(&block);
        let output = generator.into_string();
        assert!(!output.contains("x = 1"), "`{code}`: {output}");
        Parser::default()
            .parse(&output)
            .unwrap_or_else(|error| panic!("`{code}` output does not parse: {error}"));
    }
}
#[test]
fn keeps_type_function_body_namespace_stores() {
    let (mut block, model) = Parser::default()
        .luau()
        .parse_analyzed(
            "local M\nM = {}\ntype function F()\n    local value: M.Player = nil\nend\nreturn 0",
        )
        .expect("the type function must parse and analyze");

    let removed = remove_dead_stores(&mut block, &model)
        .expect("dead store removal must succeed");

    assert_eq!(
        removed, 0,
        "the reachable type-function body reads the namespace `M`"
    );
}
