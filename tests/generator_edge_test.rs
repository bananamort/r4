//! Token-preserving generator branches for synthetic and partially-tokened ASTs.

use r4::generator::{
    DenseLuaGenerator, LuaGenerator, ReadableLuaGenerator, TokenBasedLuaGenerator,
};
use r4::nodes::{
    Arguments, Block, Expression, FunctionBodyTokens, FunctionCall, FunctionCallTokens,
    FunctionStatement, Identifier, InterpolatedStringExpression, InterpolationSegment,
    LastStatement, OptionalType, ReturnStatement, Statement, StringSegment, StringType,
    TableEntryType, TableExpression, TableIndexerType, TableLiteralPropertyType, TablePropertyType,
    TableTokens, TableType, Token, TupleArguments, Type, TypeDeclarationStatement, TypeName,
    TypedIdentifier, UnionType, UnionTypeTokens, ValueSegment, VariableAssignment,
};
use r4::Parser;

fn type_name(name: &str) -> Type {
    TypeName::new(name).into()
}

fn generate(block: &Block) -> String {
    let mut generator = TokenBasedLuaGenerator::new("");
    generator.write_block(block);
    generator.into_string()
}

#[test]
fn method_type_instantiation_falls_back_without_tokens() {
    let call = FunctionCall::new(
        r4::nodes::Prefix::from_name("object"),
        Arguments::Tuple(TupleArguments::default()),
        Some(Identifier::new("method")),
    )
    .with_type_instantiation_method("method", vec![type_name("number"), type_name("string")])
    .with_tokens(FunctionCallTokens {
        colon: Some(Token::from_content(":")),
        type_instantiation_tokens: None,
    });
    let block = Block::new(
        Vec::new(),
        Some(LastStatement::Return(ReturnStatement::one(
            Expression::from(call),
        ))),
    );
    let output = generate(&block);
    assert!(
        output.contains("object:method<<number,string>>()"),
        "{output}"
    );
    Parser::default()
        .luau()
        .parse(&output)
        .unwrap_or_else(|error| panic!("failed to parse `{output}`: {error}"));
}

#[test]
fn function_return_type_and_typed_identifier_missing_tokens_are_synthesized() {
    let mut function = FunctionStatement::from_name("f", Block::default())
        .with_return_type(TypeName::new("number"));
    function.set_tokens(FunctionBodyTokens {
        function: Token::from_content("function"),
        opening_parenthese: Token::from_content("("),
        closing_parenthese: Token::from_content(")"),
        end: Token::from_content("end"),
        parameter_commas: Vec::new(),
        variable_arguments: None,
        variable_arguments_colon: None,
        return_type_colon: None,
    });
    let output = generate(&Block::new(
        vec![Statement::Function(Box::new(function))],
        None,
    ));
    assert!(output.contains("):number"), "{output}");

    let rewritten = TypedIdentifier::from(
        Identifier::new("renamed").with_token(Token::from_content("original")),
    );
    let assignment = VariableAssignment::new(vec![rewritten], vec![Expression::from(1.0)]);
    let output = generate(&Block::new(vec![Statement::LocalAssign(assignment)], None));
    assert!(output.contains("renamed"), "{output}");
    assert!(!output.contains("original"), "{output}");
}

#[test]
fn union_intersection_optional_and_table_types_synthesize_separators() {
    let union =
        UnionType::new(type_name("number"), type_name("string")).with_tokens(UnionTypeTokens {
            leading_token: Some(Token::from_content("|")),
            separators: Vec::new(),
        });
    let optional = OptionalType::new(union.clone()).with_token(Token::from_content("?"));
    let table = TableType::default()
        .with_property(TableEntryType::Property(TablePropertyType::new(
            "value",
            optional.clone(),
        )))
        .with_property(TableEntryType::from(TableLiteralPropertyType::new(
            StringType::new("\"key\"").expect("valid string type"),
            type_name("boolean"),
        )))
        .with_indexer_type(TableIndexerType::new(
            OptionalType::new(UnionType::new(type_name("number"), type_name("string"))),
            type_name("number"),
        ));
    let declaration = TypeDeclarationStatement::new("T", Type::Table(table));
    let output = generate(&Block::new(
        vec![Statement::TypeDeclaration(declaration)],
        None,
    ));
    assert!(output.contains("|number"), "{output}");
    assert!(output.contains("value:("), "{output}");
    assert!(output.contains("key"), "{output}");
    assert!(output.contains("["), "{output}");

    let union =
        UnionType::new(type_name("number"), type_name("string")).with_tokens(UnionTypeTokens {
            leading_token: None,
            separators: Vec::new(),
        });
    let declaration = TypeDeclarationStatement::new("U", Type::Union(union));
    let output = generate(&Block::new(
        vec![Statement::TypeDeclaration(declaration)],
        None,
    ));
    assert_eq!(output, "type U=number|string");
    Parser::default()
        .luau()
        .parse(&output)
        .unwrap_or_else(|error| panic!("failed to parse `{output}`: {error}"));
}

#[test]
fn interpolated_table_values_keep_the_separating_space() {
    let table = TableExpression::default().with_tokens(TableTokens {
        opening_brace: Token::from_content("{")
            .with_leading_trivia(r4::nodes::TriviaKind::Whitespace.with_content(" ")),
        closing_brace: Token::from_content("}"),
        separators: Vec::new(),
    });
    let string = InterpolatedStringExpression::new(vec![
        InterpolationSegment::String(StringSegment::from_value("before ")),
        InterpolationSegment::Value(ValueSegment::new(Expression::Table(table))),
    ]);
    let output = generate(&Block::new(
        Vec::new(),
        Some(LastStatement::Return(ReturnStatement::one(
            Expression::InterpolatedString(string),
        ))),
    ));
    assert!(output.contains("before {"), "{output}");
    Parser::default()
        .luau()
        .parse(&output)
        .unwrap_or_else(|error| panic!("failed to parse `{output}`: {error}"));
}

#[test]
fn generated_variadic_signatures_include_their_type_colons() {
    use r4::nodes::{
        FunctionAssignment, FunctionVariadicType, GenericTypePack, TypeFunctionStatement,
    };

    let local = FunctionAssignment::from_name("f", Block::default()).with_variadic_type(
        FunctionVariadicType::GenericTypePack(GenericTypePack::new("T")),
    );
    let output = generate(&Block::new(
        vec![Statement::LocalFunction(Box::new(local))],
        None,
    ));
    assert!(output.contains("...:T"), "{output}");

    let type_function = TypeFunctionStatement::from_name("f", Block::default()).with_variadic_type(
        FunctionVariadicType::GenericTypePack(GenericTypePack::new("T")),
    );
    let output = generate(&Block::new(
        vec![Statement::TypeFunction(Box::new(type_function))],
        None,
    ));
    assert!(output.contains("...:T"), "{output}");
    Parser::default()
        .luau()
        .parse(&output)
        .unwrap_or_else(|error| panic!("failed to parse `{output}`: {error}"));
}

#[test]
fn readable_and_dense_function_signatures_keep_commas_and_variadic_types() {
    use r4::nodes::{FunctionVariadicType, GenericTypePack, TypedIdentifier};

    let function = FunctionStatement::from_name("f", Block::default())
        .with_parameter(TypedIdentifier::new("a"))
        .with_parameter(TypedIdentifier::new("b"))
        .with_variadic_type(FunctionVariadicType::GenericTypePack(GenericTypePack::new(
            "T",
        )));
    let block = Block::new(vec![Statement::Function(Box::new(function))], None);

    let mut readable = ReadableLuaGenerator::default();
    readable.write_block(&block);
    let output = readable.into_string();
    assert!(output.contains("a, b"), "{output}");
    assert!(output.contains("...: T"), "{output}");
    Parser::default()
        .luau()
        .parse(&output)
        .unwrap_or_else(|error| panic!("readable signature does not parse: {error}\n{output}"));

    let mut dense = DenseLuaGenerator::default();
    dense.write_block(&block);
    let output = dense.into_string();
    assert!(output.contains("a,b"), "{output}");
    assert!(output.contains("...:T"), "{output}");
    Parser::default()
        .luau()
        .parse(&output)
        .unwrap_or_else(|error| panic!("dense signature does not parse: {error}\n{output}"));
}
