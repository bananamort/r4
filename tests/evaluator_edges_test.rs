//! Behavioral coverage for evaluator number models, comparisons, and values.

use r4::nodes::{
    BinaryExpression, BinaryOperator, DecimalNumber, ElseIfExpressionBranch, Expression,
    IfExpression, InterpolatedStringExpression, InterpolationSegment, ParentheseExpression,
    StringExpression, StringSegment, TypeCastExpression, TypeName, UnaryExpression, UnaryOperator,
    ValueSegment,
};
use r4::process::{Evaluator, LuaValue};

fn integer(value: i64) -> Expression {
    Expression::from(DecimalNumber::new_integer(value))
}

fn binary(operator: BinaryOperator, left: Expression, right: Expression) -> Expression {
    Expression::from(BinaryExpression::new(operator, left, right))
}

fn string(value: &str) -> Expression {
    StringExpression::from_value(value).into()
}

#[test]
fn integer_arithmetic_follows_lua_53_floor_and_subtype_rules() {
    let evaluator = Evaluator::default().with_integer_numbers();
    for (operator, left, right, expected) in [
        (BinaryOperator::Plus, 7, 5, LuaValue::Integer(12)),
        (BinaryOperator::Minus, 7, 5, LuaValue::Integer(2)),
        (BinaryOperator::Asterisk, 7, 5, LuaValue::Integer(35)),
        (BinaryOperator::Slash, 7, 2, LuaValue::Number(3.5)),
        (BinaryOperator::DoubleSlash, -7, 2, LuaValue::Integer(-4)),
        (BinaryOperator::DoubleSlash, 7, -2, LuaValue::Integer(-4)),
        (BinaryOperator::Percent, -7, 2, LuaValue::Integer(1)),
        (BinaryOperator::Percent, 7, -2, LuaValue::Integer(-1)),
        (BinaryOperator::Caret, 2, 3, LuaValue::Number(8.0)),
    ] {
        assert_eq!(
            evaluator.evaluate(&binary(operator, integer(left), integer(right))),
            expected,
            "{operator:?} {left} {right}"
        );
    }

    assert_eq!(
        evaluator.evaluate(&binary(BinaryOperator::DoubleSlash, integer(7), integer(0))),
        LuaValue::Unknown
    );
    assert_eq!(
        evaluator.evaluate(&binary(BinaryOperator::Percent, integer(7), integer(0))),
        LuaValue::Unknown
    );
}

#[test]
fn comparisons_cover_exact_integer_float_edges_and_strings() {
    let evaluator = Evaluator::default().with_integer_numbers();
    for (operator, left, right, expected) in [
        (
            BinaryOperator::LowerThan,
            integer(1),
            Expression::from(1.5_f64),
            LuaValue::True,
        ),
        (
            BinaryOperator::GreaterThan,
            integer(1),
            Expression::from(1.5_f64),
            LuaValue::False,
        ),
        (
            BinaryOperator::LowerThan,
            integer(1),
            Expression::from(f64::NAN),
            LuaValue::Unknown,
        ),
        (
            BinaryOperator::GreaterThan,
            integer(1),
            Expression::from(9_223_372_036_854_775_808.0_f64),
            LuaValue::False,
        ),
        (
            BinaryOperator::LowerThan,
            integer(1),
            Expression::from(-9_223_372_036_854_775_808.0_f64),
            LuaValue::False,
        ),
        (
            BinaryOperator::Equal,
            string("left"),
            string("left"),
            LuaValue::True,
        ),
        (
            BinaryOperator::NotEqual,
            string("left"),
            string("right"),
            LuaValue::True,
        ),
        (
            BinaryOperator::LowerThan,
            string("a"),
            string("b"),
            LuaValue::True,
        ),
        (
            BinaryOperator::LowerOrEqualThan,
            string("b"),
            string("a"),
            LuaValue::False,
        ),
    ] {
        assert_eq!(
            evaluator.evaluate(&binary(operator, left, right)),
            expected,
            "{operator:?}"
        );
    }
}

#[test]
fn if_expressions_and_interpolated_strings_use_the_lookup() {
    let evaluator = Evaluator::default();
    let lookup = |identifier: &r4::nodes::Identifier| match identifier.get_name().as_str() {
        "first" => Some(LuaValue::False),
        "second" => Some(LuaValue::True),
        "value" => Some(LuaValue::String(b"text".to_vec())),
        "nothing" => Some(LuaValue::Nil),
        _ => None,
    };

    let mut conditional = IfExpression::new(Expression::identifier("first"), 1, 3);
    conditional.push_branch(ElseIfExpressionBranch::new(
        Expression::identifier("second"),
        2,
    ));
    assert_eq!(
        evaluator.evaluate_with(&conditional.into(), &lookup),
        Some(LuaValue::Number(2.0))
    );

    let string = InterpolatedStringExpression::new(vec![
        InterpolationSegment::String(StringSegment::from_value("value=")),
        InterpolationSegment::Value(ValueSegment::new(Expression::identifier("value"))),
        InterpolationSegment::String(StringSegment::from_value(",missing=")),
        InterpolationSegment::Value(ValueSegment::new(Expression::identifier("nothing"))),
    ]);
    assert_eq!(
        evaluator.evaluate_with(&string.into(), &lookup),
        Some(LuaValue::String(b"value=text,missing=nil".to_vec()))
    );

    let unknown = InterpolatedStringExpression::new(vec![InterpolationSegment::Value(
        ValueSegment::new(integer(1)),
    )]);
    assert_eq!(
        evaluator.evaluate_with(&unknown.into(), &lookup),
        None,
        "an integer has no interpolated textual form"
    );
}

#[test]
fn cannot_raise_traverses_parentheses_casts_and_operators() {
    let evaluator = Evaluator::default();
    let parenthesized =
        Expression::Parenthese(Box::new(ParentheseExpression::new(Expression::from(1.0))));
    assert!(evaluator.cannot_raise(&parenthesized));

    let cast = Expression::TypeCast(TypeCastExpression::new(
        Expression::from(1.0),
        TypeName::new("number"),
    ));
    assert!(evaluator.cannot_raise(&cast));

    let arithmetic = binary(BinaryOperator::Plus, integer(1), integer(2));
    assert!(evaluator.cannot_raise(&arithmetic));
    let unknown = binary(
        BinaryOperator::Plus,
        Expression::identifier("missing"),
        integer(2),
    );
    assert!(!evaluator.cannot_raise(&unknown));

    let not = Expression::from(UnaryExpression::new(
        UnaryOperator::Not,
        Expression::from(true),
    ));
    assert!(evaluator.cannot_raise(&not));
}

#[test]
fn lua_values_convert_to_expressions_and_lua_number_strings() {
    for value in [
        LuaValue::False,
        LuaValue::True,
        LuaValue::Nil,
        LuaValue::String(b"text".to_vec()),
        LuaValue::Integer(7),
        LuaValue::Number(1.5),
    ] {
        assert!(value.to_expression().is_some());
    }
    for value in [LuaValue::Function, LuaValue::Table, LuaValue::Unknown] {
        assert!(value.to_expression().is_none());
    }

    assert_eq!(
        LuaValue::from(vec![b'a', b'b']).to_expression(),
        Some(string("ab"))
    );
    assert_eq!(
        LuaValue::from(&b"cd"[..]).to_expression(),
        Some(string("cd"))
    );
    assert_eq!(LuaValue::from(b"ef").to_expression(), Some(string("ef")));

    for (value, expected) in [
        (f64::NAN, "nan"),
        (f64::INFINITY, "inf"),
        (f64::NEG_INFINITY, "-inf"),
        (-0.0, "-0"),
        (0.0, "0"),
    ] {
        assert_eq!(
            LuaValue::Number(value).string_coercion(),
            LuaValue::from(expected)
        );
    }
    assert_eq!(LuaValue::Integer(7).string_coercion(), LuaValue::from("7"));
    assert_eq!(
        LuaValue::Number(1.25).string_coercion(),
        LuaValue::from("1.25")
    );
}

#[test]
fn evaluator_declines_unknown_and_unsupported_operands() {
    let evaluator = Evaluator::default().with_integer_numbers();
    let table = || Expression::Table(r4::nodes::TableExpression::default());

    assert_eq!(
        evaluator.evaluate(&binary(BinaryOperator::Concat, integer(1), table())),
        LuaValue::Unknown
    );
    assert_eq!(
        evaluator.evaluate(&binary(BinaryOperator::BitwiseAnd, string("x"), integer(1))),
        LuaValue::Unknown
    );
    assert_eq!(
        evaluator.evaluate(&binary(BinaryOperator::LowerThan, integer(1), string("x"))),
        LuaValue::Unknown
    );
    assert_eq!(
        evaluator.evaluate(&binary(
            BinaryOperator::LowerThan,
            integer(1),
            Expression::from(f64::NEG_INFINITY)
        )),
        LuaValue::False
    );
    assert_eq!(
        evaluator.evaluate(&binary(
            BinaryOperator::GreaterThan,
            integer(1),
            Expression::from(f64::NEG_INFINITY)
        )),
        LuaValue::True
    );
    assert_eq!(
        evaluator.evaluate(&binary(
            BinaryOperator::LowerThan,
            Expression::from(1.5),
            integer(2)
        )),
        LuaValue::True
    );
    assert_eq!(
        evaluator.evaluate(&binary(
            BinaryOperator::GreaterThan,
            string("b"),
            string("a")
        )),
        LuaValue::True
    );
    assert_eq!(
        evaluator.evaluate(&binary(
            BinaryOperator::GreaterOrEqualThan,
            string("a"),
            string("a")
        )),
        LuaValue::True
    );
    assert_eq!(
        evaluator.evaluate(&Expression::from(UnaryExpression::new(
            UnaryOperator::Minus,
            integer(2),
        ))),
        LuaValue::Integer(-2)
    );
    assert_eq!(
        evaluator.evaluate(&Expression::from(UnaryExpression::new(
            UnaryOperator::Minus,
            table(),
        ))),
        LuaValue::Unknown
    );

    let unknown_lookup = |_: &r4::nodes::Identifier| Some(LuaValue::Unknown);
    for operator in [BinaryOperator::Equal, BinaryOperator::NotEqual] {
        let expression = binary(operator, Expression::identifier("unknown"), integer(1));
        assert_eq!(evaluator.evaluate_with(&expression, &unknown_lookup), None);
    }
    let concatenated = binary(
        BinaryOperator::Concat,
        Expression::identifier("unknown"),
        integer(1),
    );
    assert_eq!(
        evaluator.evaluate_with(&concatenated, &unknown_lookup),
        None
    );

    let conditional = IfExpression::new(Expression::identifier("unknown"), 1, 2);
    assert_eq!(
        evaluator.evaluate_with(&conditional.into(), &unknown_lookup),
        None
    );

    let mut conditional = IfExpression::new(false, 1, 3);
    conditional.push_branch(ElseIfExpressionBranch::new(
        Expression::identifier("unknown"),
        2,
    ));
    assert_eq!(
        evaluator.evaluate_with(&conditional.into(), &unknown_lookup),
        None
    );

    let interpolated = InterpolatedStringExpression::new(vec![
        InterpolationSegment::Value(ValueSegment::new(Expression::from(false))),
        InterpolationSegment::String(StringSegment::from_value(" ")),
        InterpolationSegment::Value(ValueSegment::new(Expression::from(true))),
    ]);
    assert_eq!(
        evaluator.evaluate(&interpolated.into()),
        LuaValue::String(b"false true".to_vec())
    );
}
