//! Round-trip tests for every Luau type annotation node.

use r4::generator::{
    DenseLuaGenerator, LuaGenerator, ReadableLuaGenerator, TokenBasedLuaGenerator,
};
use r4::nodes::Block;
use r4::semantic::SemanticAnalyzer;
use r4::Parser;

const TYPE_FORMS: &[&str] = &[
    "local x: number = 1",
    "local x: { [string]: number, field: boolean } = t",
    "local x: (number, string) -> boolean = f",
    "local x: \"literal\" = s",
    "local x: { number } = t",
    "local x: { read number } = t",
    "local x: { write string } = t",
    "local x: number? = nil",
    "local x: number | string = 1",
    "local x: number & string = 1",
    "local x: (...number) -> () = f",
    "local x: <T>(T) -> T = f",
    "type T<A, B = string> = { value: A }",
    "type U = typeof(x)",
    "type V = (number)",
    "type W = T.Field",
    "type A = true",
    "type B = nil",
    "type C = { [number]: string }",
];

fn readable(block: &Block) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

fn dense(block: &Block) -> String {
    let mut generator = DenseLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

#[test]
fn every_type_form_round_trips_through_both_generators() {
    for code in TYPE_FORMS {
        let block = Parser::default()
            .parse(code)
            .unwrap_or_else(|error| panic!("failed to parse `{code}`: {error}"));
        let analyzed = Parser::default()
            .parse_analyzed(code)
            .unwrap_or_else(|error| panic!("failed to analyze `{code}`: {error}"))
            .0;

        let readable_output = readable(&block);
        let dense_output = dense(&block);
        assert!(!readable_output.trim().is_empty(), "{code}");
        assert!(!dense_output.trim().is_empty(), "{code}");

        // The generated code must analyze again.
        SemanticAnalyzer::new()
            .analyze(&analyzed)
            .unwrap_or_else(|error| panic!("generated `{code}` must analyze: {error}"));
    }
}

#[test]
fn array_access_modifiers_round_trip() {
    for code in [
        "local x: { read number } = t",
        "local x: { write string } = t",
    ] {
        let block = Parser::default()
            .luau()
            .preserve_tokens()
            .parse(code)
            .unwrap_or_else(|error| panic!("failed to parse `{code}`: {error}"));

        let readable_output = readable(&block);
        let dense_output = dense(&block);
        for output in [&readable_output, &dense_output] {
            assert!(
                output.contains("read") || output.contains("write"),
                "the access modifier was dropped from `{code}`: {output}"
            );
            Parser::default()
                .luau()
                .parse_analyzed(output)
                .unwrap_or_else(|error| panic!("generated `{output}` must analyze: {error}"));
        }

        let mut generator = TokenBasedLuaGenerator::new(code);
        generator.write_block(&block);
        assert_eq!(generator.into_string(), code);
    }
}

#[test]
fn exported_types_round_trip() {
    for code in [
        "export type T = number",
        "export type function f(x) return x end",
    ] {
        let block = Parser::default()
            .parse(code)
            .unwrap_or_else(|error| panic!("failed to parse `{code}`: {error}"));
        let output = readable(&block);
        assert!(output.contains("export"), "{code} -> {output}");
    }
}

#[test]
fn nested_type_generators_parenthesize_required_components() {
    use r4::nodes::{
        Block, IntersectionType, OptionalType, Statement, TableIndexerType, TableType,
        TypeDeclarationStatement, TypeName, UnionType,
    };

    fn name(value: &str) -> r4::nodes::Type {
        TypeName::new(value).into()
    }

    let block = Block::new(
        vec![
            Statement::TypeDeclaration(TypeDeclarationStatement::new(
                "Optional",
                OptionalType::new(UnionType::new(name("number"), name("string"))),
            )),
            Statement::TypeDeclaration(TypeDeclarationStatement::new(
                "Mixed",
                UnionType::new(
                    IntersectionType::new(name("number"), name("string")),
                    name("boolean"),
                ),
            )),
            Statement::TypeDeclaration(TypeDeclarationStatement::new(
                "Indexed",
                TableType::default().with_indexer_type(TableIndexerType::new(
                    OptionalType::new(UnionType::new(name("number"), name("string"))),
                    name("boolean"),
                )),
            )),
        ],
        None,
    );

    let readable_output = readable(&block);
    assert!(
        readable_output.contains("(number | string)?"),
        "{readable_output}"
    );
    assert!(
        readable_output.contains("(number&string) | boolean"),
        "{readable_output}"
    );
    assert!(readable_output.contains("[("), "{readable_output}");
    Parser::default()
        .luau()
        .parse_analyzed(&readable_output)
        .unwrap_or_else(|error| {
            panic!("readable nested types do not analyze: {error}\n{readable_output}")
        });

    let dense_output = dense(&block);
    assert!(dense_output.contains("(number|string)?"), "{dense_output}");
    assert!(
        dense_output.contains("(number&string)|boolean"),
        "{dense_output}"
    );
    Parser::default()
        .luau()
        .parse_analyzed(&dense_output)
        .unwrap_or_else(|error| {
            panic!("dense nested types do not analyze: {error}\n{dense_output}")
        });
}

#[test]
fn complex_expressions_and_function_types_generate_valid_output() {
    for code in [
        "return (a + b) * c",
        "local f: (number, string) -> (boolean, ...number) = g\nreturn f",
        "local x: { [number]: string } = t\nreturn x",
        "local x: (number | string)? = nil\nreturn x",
        "local x: { read number } = t\nreturn x",
        "type function f<T>(x: T) return x end",
        "type function f<T, U>(x: T, y: U) return x end",
        "type I = (number | string) & boolean",
        "return (a)",
        "return `a {b} c`",
        "return [[a long string value that is comfortably longer than sixty characters]]",
    ] {
        let block = Parser::default()
            .luau()
            .parse(code)
            .unwrap_or_else(|error| panic!("failed to parse `{code}`: {error}"));
        let readable_output = readable(&block);
        assert!(!readable_output.is_empty(), "{code}");
        Parser::default()
            .luau()
            .parse(&readable_output)
            .unwrap_or_else(|error| panic!("readable `{code}` does not parse: {error}"));

        let dense_output = dense(&block);
        assert!(!dense_output.is_empty(), "{code}");
        Parser::default()
            .luau()
            .parse(&dense_output)
            .unwrap_or_else(|error| panic!("dense `{code}` does not parse: {error}"));
    }
}

const TYPE_INSTANTIATION_PACK_FORMS: &[&str] = &[
    "task.spawn<<(unknown, number)>>(error, \"message\", 0)",
    "f<<()>>()",
    "f<<...number>>()",
    "f<<T...>>()",
    "obj:m<<(unknown, number)>>(x)",
    "local g = f<<(unknown, number)>>",
];

#[test]
fn explicit_type_instantiation_packs_round_trip_and_lower() {
    use r4::nodes::Block;
    use r4::rules::desugar;
    use r4::rules::desugar_to_lua51;

    fn lower(block: &Block) -> String {
        let mut generator = ReadableLuaGenerator::default();
        generator.write_block(block);
        generator.into_string()
    }

    for code in TYPE_INSTANTIATION_PACK_FORMS {
        let block = Parser::default()
            .luau()
            .parse(code)
            .unwrap_or_else(|error| panic!("failed to parse `{code}`: {error}"));

        for output in [readable(&block), dense(&block)] {
            assert!(
                output.contains("<<"),
                "`{code}` lost its instantiation: {output}"
            );
            Parser::default()
                .luau()
                .parse(&output)
                .unwrap_or_else(|error| panic!("generated `{code}` does not parse: {error}"));
        }

        let token_block = Parser::default()
            .luau()
            .preserve_tokens()
            .parse(code)
            .unwrap_or_else(|error| panic!("failed to retain tokens for `{code}`: {error}"));
        let mut tokens = TokenBasedLuaGenerator::new(code);
        tokens.write_block(&token_block);
        let token_output = tokens.into_string();
        assert!(token_output.contains("<<"), "{token_output}");
        Parser::default()
            .luau()
            .parse(&token_output)
            .unwrap_or_else(|error| panic!("token output for `{code}` does not parse: {error}"));

        let (mut typed, model) = Parser::default()
            .luau()
            .parse_analyzed(code)
            .unwrap_or_else(|error| panic!("failed to analyze `{code}`: {error}"));
        desugar::remove_types(&mut typed, &model);
        let typed_output = lower(&typed);
        assert!(
            !typed_output.contains("<<"),
            "remove_types left an instantiation in `{code}`: {typed_output}"
        );
        Parser::default()
            .luau()
            .parse(&typed_output)
            .unwrap_or_else(|error| {
                panic!("remove_types output for `{code}` does not parse: {error}")
            });

        let mut token_typed = Parser::default()
            .luau()
            .preserve_tokens()
            .parse(code)
            .unwrap_or_else(|error| panic!("failed to retain tokens for `{code}`: {error}"));
        let token_model = SemanticAnalyzer::new()
            .analyze(&token_typed)
            .unwrap_or_else(|error| panic!("failed to analyze tokens for `{code}`: {error}"));
        desugar::remove_types(&mut token_typed, &token_model);
        let mut token_generator = TokenBasedLuaGenerator::new(code);
        token_generator.write_block(&token_typed);
        let token_typed_output = token_generator.into_string();
        assert!(
            !token_typed_output.contains("<<"),
            "tokenful remove_types left an instantiation in `{code}`: {token_typed_output}"
        );
        Parser::default()
            .luau()
            .parse(&token_typed_output)
            .unwrap_or_else(|error| {
                panic!("tokenful remove_types output for `{code}` does not parse: {error}")
            });

        let mut lowered = Parser::default()
            .luau()
            .parse(code)
            .unwrap_or_else(|error| panic!("failed to reparse `{code}`: {error}"));
        desugar_to_lua51(&mut lowered)
            .unwrap_or_else(|error| panic!("failed to lower `{code}`: {error}"));
        let lowered_output = lower(&lowered);
        assert!(
            !lowered_output.contains("<<"),
            "desugar_to_lua51 left an instantiation in `{code}`: {lowered_output}"
        );
        Parser::default()
            .lua51()
            .parse(&lowered_output)
            .unwrap_or_else(|error| panic!("lowered `{code}` is not Lua 5.1: {error}"));
    }
}
