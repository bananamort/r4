use crate::nodes::{
    Block, Expression, FieldExpression, FunctionCall, Prefix, TypeInstantiationExpression,
};
use crate::process::{DefaultVisitor, NodeProcessor, NodeVisitor};
use crate::semantic::SemanticModel;

#[derive(Debug, Default)]
struct Processor {}

impl NodeProcessor for Processor {
    fn process_expression(&mut self, expression: &mut Expression) {
        if let Expression::Call(call) = expression {
            self.process_function_call(call);
        }
    }

    fn process_function_call(&mut self, call: &mut FunctionCall) {
        if !call.has_method() {
            return;
        }

        let replace_with: Option<Prefix> = match call.get_prefix() {
            Prefix::Identifier(identifier) => Some(identifier.clone().into()),
            Prefix::Parenthese(parenthese) => match *parenthese.inner_expression() {
                Expression::If(_)
                | Expression::Index(_)
                | Expression::Field(_)
                | Expression::Function(_)
                | Expression::Binary(_)
                | Expression::Table(_)
                | Expression::Unary(_)
                | Expression::VariableArguments(_)
                | Expression::TypeCast(_)
                | Expression::TypeInstantiation(_)
                | Expression::InterpolatedString(_)
                | Expression::Parenthese(_)
                | Expression::Call(_) => None,

                Expression::Nil(_)
                | Expression::True(_)
                | Expression::False(_)
                | Expression::String(_)
                | Expression::Number(_)
                | Expression::Identifier(_) => Some(parenthese.inner_expression().clone().into()),
            },
            _ => None,
        };

        if let Some(new_prefix) = replace_with {
            let method_types = call.take_method_type_instantiation();
            let type_tokens = call.take_type_instantiation_tokens();
            let method_name = call
                .take_method()
                .expect("method name is expected to exist");
            assert!(
                method_types.is_some() || type_tokens.is_none(),
                "method type instantiation tokens require method types"
            );

            let mut lowered_prefix: Prefix =
                FieldExpression::new(new_prefix.clone(), method_name).into();
            if let Some(types) = method_types {
                let mut instantiation =
                    TypeInstantiationExpression::from_type_parameters(lowered_prefix, types);
                if let Some(tokens) = type_tokens {
                    instantiation.set_tokens(tokens);
                }
                lowered_prefix = instantiation.into();
            }

            *call.mutate_prefix() = lowered_prefix;
            call.mutate_arguments()
                .insert(0, Expression::from(new_prefix));
        }
    }
}

/// Converts method calls with identifier prefixes to regular function calls.
///
/// This pass transforms calls like `obj:method()` into `obj.method(obj)`.
pub fn remove_method_call(block: &mut Block, _model: &SemanticModel) {
    let mut processor = Processor::default();
    DefaultVisitor::visit_block(block, &mut processor);
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::generator::LuaGenerator;
    use crate::rules::test_support::{analyze, analyze_luau_with_tokens, generate};

    #[test]
    fn rewrites_method_calls_as_function_calls() {
        let (mut block, model) = analyze("obj:method(1)");

        remove_method_call(&mut block, &model);

        insta::assert_snapshot!(generate(&block).trim(), @"obj.method(obj, 1)");
    }

    #[test]
    fn preserves_method_type_instantiation() {
        let (mut block, model) = analyze_luau_with_tokens("obj:m<<T>>(1)");

        remove_method_call(&mut block, &model);

        let output = generate(&block);
        assert!(
            output.contains("obj.m<<T>>(obj, 1)"),
            "unexpected: {output}"
        );

        let mut token_generator = crate::generator::TokenBasedLuaGenerator::new("obj:m<<T>>(1)");
        crate::generator::LuaGenerator::write_block(&mut token_generator, &block);
        let token_output = token_generator.into_string();
        assert!(
            token_output.replace(' ', "") == "obj.m<<T>>(obj,1)",
            "tokens were not preserved: {token_output}"
        );
    }
    #[test]
    fn preserves_pack_method_type_instantiation() {
        let (mut block, model) = analyze("obj:m<<(unknown, number)>>(x)");

        remove_method_call(&mut block, &model);

        let output = generate(&block);
        assert!(output.contains("obj.m<<("), "{output}");
        assert!(output.contains("(obj, x)"), "{output}");
        crate::Parser::default()
            .parse(&output)
            .unwrap_or_else(|error| panic!("lowered method call does not parse: {error}"));
    }

}
