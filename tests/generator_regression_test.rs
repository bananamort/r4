//! Boundary regression tests for code generation.

use r4::generator::{
    DenseLuaGenerator, LuaGenerator, ReadableLuaGenerator, TokenBasedLuaGenerator,
};
use r4::nodes::{
    AssignmentKind, Block, Expression, FunctionExpression, ReturnStatement, TypedIdentifier,
    VariableAssignment,
};
use r4::Parser;

#[test]
fn dense_wrapping_preserves_multi_byte_prefixes() {
    let block = Parser::default()
        .parse("return f('α')()")
        .expect("the call must parse");
    let mut generator = DenseLuaGenerator::new(7);
    generator.write_block(&block);
    let output = generator.into_string();

    assert!(
        output.contains('α'),
        "the multi-byte prefix was corrupted: {output}"
    );
    Parser::default()
        .parse_analyzed(&output)
        .unwrap_or_else(|error| panic!("wrapped output does not analyze: {error}\n{output}"));
}

#[test]
fn bare_local_throwaway_does_not_shadow_a_user_binding() {
    let mut block = Parser::default()
        .parse("local ____darklua_throwaway_var = 1\nreturn ____darklua_throwaway_var")
        .expect("the program must parse");
    block.push_statement(VariableAssignment::new(Vec::new(), Vec::new()));

    for output in [readable(&block), dense(&block), token_based(&block)] {
        assert_eq!(
            output.matches("____darklua_throwaway_var").count(),
            2,
            "the bare local reused the user binding: {output}"
        );
        Parser::default()
            .parse_analyzed(&output)
            .unwrap_or_else(|error| panic!("generated output does not analyze: {error}\n{output}"));
    }
}

#[test]
fn nested_function_throwaways_avoid_the_user_binding() {
    let bare = VariableAssignment::new(Vec::new(), Vec::new());
    let short_const = VariableAssignment::new(
        vec![TypedIdentifier::new("value")],
        vec![true.into(), false.into()],
    )
    .with_assignment_kind(AssignmentKind::Const);

    for inner in [bare, short_const] {
        let function = FunctionExpression::from_block(Block::from(inner));
        let mut block = Block::default();
        block
            .push_statement(VariableAssignment::from_variable("____r4_throwaway").with_value(true));
        block.push_statement(
            VariableAssignment::from_variable("f").with_value(Expression::from(function)),
        );
        block.set_last_statement(ReturnStatement::one(Expression::identifier("f")));

        for output in [readable(&block), dense(&block), token_based(&block)] {
            assert!(
                output.contains("____r4_throwaway_1"),
                "the nested function reused the user binding: {output}"
            );
            Parser::default()
                .luau()
                .parse_analyzed(&output)
                .unwrap_or_else(|error| {
                    panic!("nested throwaway output does not analyze: {error}\n{output}")
                });
        }
    }
}

#[test]
fn empty_assignment_has_a_non_panicking_last_token() {
    let mut assignment = VariableAssignment::new(Vec::new(), Vec::new());
    let _ = assignment.mutate_last_token();
    assert!(assignment.get_tokens().is_some());
}

fn readable(block: &r4::nodes::Block) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

fn dense(block: &r4::nodes::Block) -> String {
    let mut generator = DenseLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

fn token_based(block: &r4::nodes::Block) -> String {
    let mut generator = TokenBasedLuaGenerator::new("");
    generator.write_block(block);
    generator.into_string()
}


#[test]
fn generators_expose_and_update_their_target_dialect() {
    let mut generator = DenseLuaGenerator::default();
    assert_eq!(generator.target_dialect(), r4::Dialect::Default);
    generator.set_dialect(r4::Dialect::Lua51);
    assert_eq!(generator.target_dialect(), r4::Dialect::Lua51);
    let generator = generator.with_dialect(r4::Dialect::Luau);
    assert_eq!(generator.target_dialect(), r4::Dialect::Luau);
}
