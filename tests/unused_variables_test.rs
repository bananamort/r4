//! Tests for unused-variable removal and its typed errors.

use r4::generator::{LuaGenerator, ReadableLuaGenerator};
use r4::nodes::{Block, Expression, Statement, TypedIdentifier, VariableAssignment};
use r4::rules::canonicalize::{remove_unused_variables, UnusedVariableError};
use r4::semantic::SemanticAnalyzer;
use r4::Parser;

fn analyze(code: &str) -> (Block, r4::semantic::SemanticModel) {
    Parser::default()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("failed to analyze `{code}`: {error}"))
}

fn analyze_lua52(code: &str) -> (Block, r4::semantic::SemanticModel) {
    Parser::default()
        .lua52()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("failed to analyze Lua 5.2 `{code}`: {error}"))
}

fn generate(block: &Block) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

#[test]
fn unused_variable_errors_render() {
    for error in [
        UnusedVariableError::UnresolvedDeclaration {
            name: "x".to_owned(),
            line: Some(1),
        },
        UnusedVariableError::UnresolvedDeclaration {
            name: "x".to_owned(),
            line: None,
        },
    ] {
        assert!(!error.to_string().is_empty());
    }
}

#[test]
fn a_declaration_missing_from_the_model_is_rejected() {
    let block = Parser::default().parse("return 1").expect("parse");
    let model = SemanticAnalyzer::new().analyze(&block).expect("analyze");

    let mut mutated: Block = block;
    mutated.push_statement(Statement::LocalAssign(VariableAssignment::new(
        vec![TypedIdentifier::new("y")],
        vec![Expression::from(1.0)],
    )));

    let error = remove_unused_variables(&mut mutated, &model)
        .expect_err("an unresolved declaration is reported");
    assert!(matches!(
        error,
        UnusedVariableError::UnresolvedDeclaration { .. }
    ));
}

#[test]
fn removes_unused_locals() {
    let mut block = Parser::default()
        .parse("local unused = 1\nlocal used = 2\nreturn used")
        .expect("parse");
    let model = SemanticAnalyzer::new().analyze(&block).expect("analyze");
    let removed = remove_unused_variables(&mut block, &model).expect("removes");
    assert!(removed >= 1);
}
#[test]
fn reads_only_in_unreachable_blocks_do_not_keep_locals_alive() {
    let cases = [
        "local unused = 1\ndo return 2 end\nprint(unused)",
        "local utility = function() return 1 end\ndo return 2 end\nprint(utility)",
        "local unused = 1\nwhile true do\n    do continue end\n    print(unused)\nend\nreturn 2",
        "local function helper()\n    local unused = 1\n    do return 2 end\n    print(unused)\nend\nreturn helper",
        "local helper = function()\n    local unused = 1\n    do return 2 end\n    print(unused)\nend\nreturn helper",
    ];

    for code in cases {
        let (mut block, model) = analyze(code);
        let removed = remove_unused_variables(&mut block, &model)
            .unwrap_or_else(|error| panic!("`{code}`: {error}"));
        assert!(removed >= 1, "`{code}` was not optimized");
        let output = generate(&block);
        assert!(!output.contains("local unused"), "`{code}`: {output}");
        Parser::default()
            .parse(&output)
            .unwrap_or_else(|error| panic!("`{code}` output does not parse: {error}"));
    }
}

#[test]
fn goto_unreachable_reads_do_not_keep_locals_alive() {
    let (mut block, model) =
        analyze_lua52("local unused = 1\ngoto done\nprint(unused)\n::done::\nreturn 2");

    let removed = remove_unused_variables(&mut block, &model).expect("unused removal");

    assert_eq!(removed, 1);
    let output = generate(&block);
    assert!(!output.contains("local unused"), "{output}");
    Parser::default().parse(&output).expect("output parses");
}

#[test]
fn captured_reads_only_in_unreachable_closure_blocks_are_ignored() {
    let (mut block, model) = analyze(
        "local captured = 1\nlocal function f()\n    do return 2 end\n    print(captured)\nend\nreturn f",
    );

    remove_unused_variables(&mut block, &model).expect("unused removal");

    let output = generate(&block);
    assert!(!output.contains("local captured"), "{output}");
    Parser::default().parse(&output).expect("output parses");
}

#[test]
fn reachable_type_function_body_keeps_namespace_reads() {
    let (mut block, model) = analyze(
        "local M = {}\ntype function F()\n    local value: M.Player = nil\n    return nil\nend\nreturn 0",
    );

    remove_unused_variables(&mut block, &model).expect("unused removal");

    let output = generate(&block);
    assert!(output.contains("local M"), "{output}");
    Parser::default().parse(&output).expect("output parses");

    let mut reparsed = Parser::default()
        .parse(&output)
        .expect("output parses for re-analysis");
    let reparsed_model = SemanticAnalyzer::new()
        .analyze(&reparsed)
        .expect("the cleaned type function must analyze");
    r4::rules::rename::variables::rename_variables(&mut reparsed, &reparsed_model)
        .expect("renaming the cleaned type function must succeed");
}

#[test]
fn unreachable_type_function_body_does_not_keep_namespace_reads() {
    let (mut block, model) = analyze(
        "local M = {}\ndo return 0 end\ntype function F()\n    local value: M.Player = nil\nend",
    );

    remove_unused_variables(&mut block, &model).expect("unused removal");

    let output = generate(&block);
    assert!(!output.contains("local M"), "{output}");
}

#[test]
fn reachable_type_field_namespace_keeps_its_local() {
    let (mut block, model) = analyze("local M = {}\nlocal value: M.Player = nil\nreturn value");

    remove_unused_variables(&mut block, &model).expect("unused removal");

    let output = generate(&block);
    assert!(output.contains("local M"), "{output}");
    assert!(output.contains("M.Player"), "{output}");
    Parser::default().parse(&output).expect("output parses");
}
