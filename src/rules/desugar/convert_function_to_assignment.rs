use std::mem;

use crate::nodes::{
    AssignStatement, Block, FieldExpression, FunctionExpression, FunctionStatement, Identifier,
    Statement, Token, TriviaKind, TypedIdentifier, Variable,
};
use crate::process::{DefaultVisitor, NodeProcessor, NodeVisitor};
use crate::semantic::SemanticModel;

struct Processor;

impl Processor {
    fn convert(function: &mut FunctionStatement) -> Statement {
        let name = function.get_name();

        let base = name.get_name().clone();
        let fields = name.get_field_names().clone();
        let method = name.get_method().cloned();

        let variable = if fields.is_empty() {
            match &method {
                Some(method) => Variable::from(FieldExpression::new(base, method.clone())),
                None => Variable::from(base),
            }
        } else {
            let mut fields_iter = fields.iter().cloned().chain(method.iter().cloned());
            let mut current = FieldExpression::new(
                base,
                fields_iter
                    .next()
                    .expect("a non-empty field list has a first field"),
            );
            for field in fields_iter {
                current = FieldExpression::new(current, field);
            }
            Variable::from(current)
        };

        let attributes = function.attributes().clone();
        let generic_parameters = function.get_generic_parameters().cloned();
        let variadic_type = function.get_variadic_type().cloned();
        let return_type = function.get_return_type().cloned();
        let mut tokens = function.get_tokens().cloned();

        let mut expression = FunctionExpression::new(
            mem::take(function.mutate_block()),
            mem::take(function.mutate_parameters()),
            function.is_variadic(),
        )
        .with_attributes(attributes);

        if let Some(generic_parameters) = generic_parameters {
            expression.set_generic_parameters(generic_parameters);
        }
        if let Some(variadic_type) = variadic_type {
            expression.set_variadic_type(variadic_type);
        }
        if let Some(return_type) = return_type {
            expression.set_return_type(return_type);
        }
        if method.is_some() {
            let original_parameter_count = expression.parameters_count();
            expression
                .mutate_parameters()
                .insert(0, TypedIdentifier::from(Identifier::new("self")));
            if original_parameter_count > 0 {
                if let Some(tokens) = tokens.as_mut() {
                    tokens.parameter_commas.insert(
                        0,
                        Token::from_content(",")
                            .with_trailing_trivia(TriviaKind::Whitespace.with_content(" ")),
                    );
                }
            }
        }

        if let Some(tokens) = tokens {
            expression.set_tokens(tokens);
        }

        AssignStatement::from_variable(variable, expression).into()
    }
}

impl NodeProcessor for Processor {
    fn process_statement(&mut self, statement: &mut Statement) {
        if let Statement::Function(function) = statement {
            *statement = Self::convert(function);
        }
    }
}

/// Converts function statements into regular assignments.
///
/// `function value.name(...)` becomes `value.name = function(...)`, and a
/// method definition becomes a field assignment with the implicit `self`
/// parameter made explicit.
pub fn convert_function_to_assignment(block: &mut Block, _model: &SemanticModel) {
    let mut processor = Processor;
    DefaultVisitor::visit_block(block, &mut processor);
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::generator::LuaGenerator;
    use crate::rules::test_support::{analyze, generate};

    #[test]
    fn converts_function_statements_to_assignments() {
        let (mut block, model) = analyze("function f(a) return a end");

        convert_function_to_assignment(&mut block, &model);

        let output = generate(&block);
        assert!(output.contains("f = function(a)"), "unexpected: {output}");
    }

    #[test]
    fn keeps_dotted_targets() {
        let (mut block, model) = analyze("function a.b.c(x) end");

        convert_function_to_assignment(&mut block, &model);

        insta::assert_snapshot!(generate(&block).trim(), @"a.b.c = function(x) end");
    }

    #[test]
    fn preserves_function_metadata() {
        let (mut block, model) = crate::rules::test_support::analyze_luau_with_tokens(
            "@native function f<T>(value: T, ...: string): number\n    return 1\nend",
        );

        convert_function_to_assignment(&mut block, &model);

        let output = generate(&block);
        assert!(
            output.contains("@native"),
            "attributes were dropped: {output}"
        );
        assert!(
            output.contains("function<T>"),
            "generics were dropped: {output}"
        );
        assert!(
            output.contains("value: T"),
            "parameter types were dropped: {output}"
        );
        assert!(
            output.contains("...: string"),
            "variadic type was dropped: {output}"
        );
        assert!(
            output.contains("): number"),
            "return type was dropped: {output}"
        );

        crate::Parser::default()
            .luau()
            .parse_analyzed(&output)
            .unwrap_or_else(|error| panic!("lowered function does not reparse: {error}\n{output}"));
    }

    #[test]
    fn formats_the_inserted_self_parameter_with_tokens() {
        let code = "@native function t:m(x: number) end";
        let (mut block, model) = crate::rules::test_support::analyze_luau_with_tokens(code);

        convert_function_to_assignment(&mut block, &model);

        let mut generator = crate::generator::TokenBasedLuaGenerator::new(code);
        crate::generator::LuaGenerator::write_block(&mut generator, &block);
        let output = generator.into_string();
        assert!(
            output.contains("self, x: number"),
            "the inserted self parameter was not spaced: {output}"
        );
        crate::Parser::default()
            .luau()
            .parse_analyzed(&output)
            .unwrap_or_else(|error| {
                panic!("token-preserving output must parse: {error}\n{output}")
            });

        let mut stripped = block.clone();
        crate::rules::formatting::remove_spaces(&mut stripped);
        let mut generator = crate::generator::TokenBasedLuaGenerator::new(code);
        crate::generator::LuaGenerator::write_block(&mut generator, &stripped);
        let output = generator.into_string();
        assert!(
            output.contains("self,x: number"),
            "remove_spaces did not strip the inserted comma space: {output}"
        );
        crate::Parser::default()
            .luau()
            .parse_analyzed(&output)
            .unwrap_or_else(|error| {
                panic!("stripped token-preserving output must parse: {error}\n{output}")
            });
    }
}
