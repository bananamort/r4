//! Direct method coverage for node accessors and builders that parsing does
//! not reach.

use r4::nodes::*;
use r4::Parser;

fn number(name: &str) -> Type {
    TypeName::new(name).into()
}

#[test]
fn table_type_entry_methods() {
    use r4::nodes::{StringType, TableLiteralPropertyType};

    let literal = TableLiteralPropertyType::new(
        StringType::new("\"key\"").expect("valid string type"),
        number("number"),
    );
    assert_eq!(literal.get_string().get_value(), b"key");
    assert!(matches!(literal.get_type(), Type::Name(_)));
    let mut literal = literal;
    let _ = literal.mutate_string();
    let _ = literal.mutate_type();
    assert_eq!(literal.get_modifier(), None);
    literal = literal.with_modifier(TablePropertyModifier::Read);
    assert_eq!(literal.get_modifier(), Some(&TablePropertyModifier::Read));

    let mut table = TableType::default().with_property(TableEntryType::from(literal));
    assert_eq!(table.iter_mut_entries().count(), 1);
    assert!(table.get_tokens().is_none());
    table.remove_tokens();
}

#[test]
fn generic_parameter_pack_methods() {
    use r4::nodes::{
        GenericParametersWithDefaults, GenericTypePack, GenericTypePackWithDefault,
        TypeVariableWithDefault,
    };

    let mut pack = GenericTypePack::new("A");
    assert_eq!(pack.get_name().get_name().as_str(), "A");
    let _ = pack.mutate_name();
    assert!(pack.get_token().is_none());
    let _ = pack.mutate_last_token();

    let mut variable = TypeVariableWithDefault::new(Identifier::new("A"), number("number"));
    let _ = variable.mutate_type_variable();
    let _ = variable.mutate_default_type();

    let mut pack_default =
        GenericTypePackWithDefault::new(GenericTypePack::new("A"), TypePack::default());
    let _ = pack_default.mutate_generic_type_pack();
    let _ = pack_default.mutate_default_type();

    let mut with_defaults =
        GenericParametersWithDefaults::from_generic_type_pack_with_default(pack_default);
    with_defaults.push_generic_type_pack_with_default(GenericTypePackWithDefault::new(
        GenericTypePack::new("B"),
        TypePack::default(),
    ));
    let _ = with_defaults.get_tokens();
}

#[test]
fn if_statement_methods() {
    use r4::nodes::{IfBranch, IfStatement};

    let statement = IfStatement::new(Vec::new(), None);
    assert_eq!(statement.iter_branches().count(), 0);
    let mut empty = IfStatement::new(
        vec![IfBranch::new(Expression::identifier("b"), Block::default())],
        None,
    );
    assert_eq!(empty.iter_branches().count(), 1);
    let _ = empty.get_tokens();
    let _ = empty.mutate_tokens();
    let _ = empty.mutate_all_blocks();
    empty.push_new_branch(Expression::identifier("c"), Block::default());
    empty.push_branch(IfBranch::new(Expression::identifier("d"), Block::default()));
    assert_eq!(empty.iter_branches().count(), 3);
    let mut branch = IfBranch::new(Expression::identifier("e"), Block::default());
    let _ = branch.take_block();
    assert!(branch.get_block().is_empty());
    empty.retain_branches_mut(|branch| matches!(branch.get_condition(), Expression::Identifier(_)));
    assert_eq!(empty.iter_branches().count(), 3);
    empty = empty.with_else_block(Block::default());
    empty.set_else_block(Block::default());
    assert!(empty.get_else_block().is_some());
    let _ = statement.get_tokens();
}

#[test]
fn interpolated_string_methods() {
    use r4::nodes::{InterpolatedStringExpression, InterpolationSegment, StringSegment};

    let mut string = InterpolatedStringExpression::new(Vec::new());
    assert!(string.is_empty());
    string.push_segment(InterpolationSegment::String(
        StringSegment::new("x").expect("valid"),
    ));
    let _ = string.iter_segments().count();
    let _ = string.mutate_first_token();
    let _ = string.mutate_last_token();
    let _ = string.get_tokens();
}

#[test]
fn attribute_argument_methods() {
    use r4::nodes::{AttributeGroupElement, AttributeTupleArguments};

    let mut element = AttributeGroupElement::new("a");
    element.set_arguments(AttributeArguments::Tuple(AttributeTupleArguments::default()));
    assert!(element.get_arguments().is_some());
    element.remove_arguments();
    assert!(element.get_arguments().is_none());

    let mut attributes = Attributes::new();
    attributes.append_attribute(Attribute::Name(NamedAttribute::new("x")));
    attributes.filter_attributes(|_| true);
}

#[test]
fn local_assignment_methods() {
    use r4::nodes::{TypedIdentifier, VariableAssignment};

    let mut assignment =
        VariableAssignment::new(vec![TypedIdentifier::new("a")], vec![Expression::from(1.0)]);
    assert_eq!(assignment.variables_len(), 1);
    assert_eq!(assignment.values_len(), 1);
    assignment.push_value(Expression::from(2.0));
    assignment.extend_values(vec![Expression::from(3.0)]);
    assignment.append_assignment(TypedIdentifier::new("b"), Expression::nil());
    assert_eq!(assignment.variables_len(), 2);
    assert_eq!(assignment.values_len(), 4);
    // `for_each_assignment` iterates the variables, pairing each with a value.
    let pairs = std::cell::Cell::new(0);
    let values_seen = std::cell::Cell::new(0);
    assignment.for_each_assignment(|_, value| {
        pairs.set(pairs.get() + 1);
        if value.is_some() {
            values_seen.set(values_seen.get() + 1);
        }
    });
    assert_eq!(pairs.get(), 2);
    assert_eq!(values_seen.get(), 2);
    let _ = assignment.mutate_tokens();
    let _ = assignment.get_tokens();
}

#[test]
fn token_methods() {
    use r4::nodes::{Position, Token};

    let token = Token::from_position(Position::line_number("x", 3));
    assert_eq!(token.read("x").expect("content token"), "x");
    assert_eq!(token.get_line_number(), Some(3));
    let _ = token.get_end();
    let _ = token.get_start();
    let mut token = token;
    token.remove_tokens();
}

#[test]
fn function_expression_methods() {
    use r4::nodes::{FunctionExpression, TypedIdentifier};

    let mut function = FunctionExpression::default();
    assert!(!function.has_parameters());
    assert!(!function.is_generic());
    function = function.with_parameters(vec![TypedIdentifier::new("a")]);
    function.set_variadic(true);
    let _ = function.mutate_first_token();
    let _ = function.mutate_last_token();
    let _ = function.get_tokens();
}

#[test]
fn if_expression_methods() {
    use r4::nodes::IfExpression;

    let mut expression = IfExpression::new(
        Expression::identifier("a"),
        Expression::from(1.0),
        Expression::from(2.0),
    );
    assert!(matches!(
        expression.get_condition(),
        Expression::Identifier(_)
    ));
    assert!(matches!(expression.get_result(), Expression::Number(_)));
    assert!(matches!(
        expression.get_else_result(),
        Expression::Number(_)
    ));
    assert_eq!(expression.iter_branches().count(), 0);
    expression.clear_elseif_branches();
    expression.retain_elseif_branches_mut(|_| true);
    assert!(expression.remove_branch(0).is_none());
    let _ = expression.mutate_first_token();
    let _ = expression.mutate_last_token();
}

#[test]
fn table_expression_methods() {
    use r4::nodes::{TableExpression, TableFieldEntry};

    let mut table = TableExpression::default();
    assert!(table.is_empty());
    let mut entry = TableFieldEntry::new(Identifier::new("a"), Expression::from(1.0));
    let _ = entry.mutate_field();
    table = table.append_entry(entry);
    {
        let entries = table.mutate_entries();
        let _ = entries.len();
    }
    let _ = table.mutate_first_token();
}

#[test]
fn type_name_methods() {
    use r4::nodes::TypeParameters;

    let type_name = TypeName::new("Base");
    let _ = type_name.get_type_parameters();
    let _ = type_name.has_type_parameters();

    let mut parameters = TypeParameters::new(number("number"));
    assert!(!parameters.is_empty());
    parameters.push_parameter(number("string"));
    let _ = parameters.iter().count();
    let _ = parameters.iter_mut().count();
    let _ = parameters.mutate_last_token();
    let _ = parameters.get_tokens();
    let _ = parameters.with_parameter(number("boolean"));
}

#[test]
fn string_and_number_methods() {
    use r4::nodes::{NumberExpression, StringExpression};

    let string = StringExpression::from_value("value");
    assert_eq!(string.get_value(), b"value");
    assert_eq!(string.clone().into_value(), b"value".to_vec());
    assert_eq!(string.into_string(), Some("value".to_owned()));

    let mut number: NumberExpression = "123".parse().expect("valid number");
    assert_eq!(number.compute_value(), 123.0);
    let _ = number.mutate_token();
    let _ = number.get_token();
    number = number.with_token(Token::from_content("123"));
    number.set_uppercase(true);
}

#[test]
fn type_pack_and_union_methods() {
    use r4::nodes::{TypePack, UnionType};

    let mut pack = TypePack::default();
    let _ = pack.iter_mut().count();
    let _ = pack.mutate_tokens();
    let _ = pack.mutate_last_token();
    let _ = pack.get_tokens();

    let mut union = UnionType::new(number("number"), number("string"));
    assert!(
        matches!(union.first_type(), Type::Name(name) if name.get_type_name().get_name().as_str() == "number")
    );
    assert!(
        matches!(union.last_type(), Type::Name(name) if name.get_type_name().get_name().as_str() == "string")
    );
    assert_eq!(union.iter_types().count(), 2);
    union.remove_leading_token();
    let _ = union.mutate_last_token();
}

#[test]
fn parse_is_referenced() {
    let _ = Parser::default();
}

#[test]
fn table_type_modifier_and_token_methods() {
    use r4::nodes::{
        StringType, TableEntryType, TableIndexTypeTokens, TableIndexerType,
        TableLiteralPropertyType, TablePropertyModifier, TablePropertyType,
        TablePropertyTypeTokens, TableType, TableTypeTokens, Token,
    };

    let read = TablePropertyModifier::Read;
    let write = TablePropertyModifier::Write;

    // Named property (`name: Type`).
    let mut property = TablePropertyType::new("name", number("number"));
    assert!(property.get_modifier().is_none());
    property.set_modifier(read.clone());
    property.set_modifier(read.clone()); // equal modifier: early return
    assert_eq!(property.get_modifier(), Some(&read));
    property = property.with_tokens(TablePropertyTypeTokens {
        colon: Token::from_content(":"),
        modifier: Some(Token::from_content("read")),
    });
    property.set_modifier(write.clone()); // clears the stale modifier token
    property.set_modifier(write.clone());
    property.set_modifier(read.clone());
    assert!(property.get_tokens().is_some());
    property.remove_modifier();
    property.remove_modifier();
    assert!(property.get_modifier().is_none());
    let _ = property.get_identifier();
    let _ = property.get_type();
    let _ = property.mutate_type();

    // String literal property (`"key": Type`).
    let mut literal = TableLiteralPropertyType::new(
        StringType::new("\"key\"").expect("valid string type"),
        number("number"),
    );
    literal.set_modifier(read.clone());
    literal.set_modifier(read.clone());
    literal = literal.with_tokens(TableIndexTypeTokens {
        opening_bracket: Token::from_content("["),
        closing_bracket: Token::from_content("]"),
        colon: Token::from_content(":"),
        modifier: Some(Token::from_content("read")),
    });
    literal.set_modifier(write.clone());
    literal.remove_modifier();
    assert!(literal.get_tokens().is_some());
    let _ = literal.get_string();
    let _ = literal.mutate_string();
    let _ = literal.get_type();
    let _ = literal.mutate_type();

    // Indexer (`[K]: V`).
    let mut indexer = TableIndexerType::new(number("string"), number("number"));
    indexer.set_modifier(read.clone());
    indexer.set_modifier(read.clone());
    let indexer = indexer.with_modifier(write.clone());
    assert_eq!(indexer.get_modifier(), Some(&write));
    let _ = indexer.get_key_type();
    let _ = indexer.get_value_type();

    // Entry dispatch for every variant.
    for mut entry in [
        TableEntryType::Property(property.clone()),
        TableEntryType::Literal(literal.clone()),
        TableEntryType::Indexer(TableIndexerType::new(number("string"), number("number"))),
    ] {
        entry.set_modifier(read.clone());
        entry.set_modifier(read.clone());
        entry.remove_modifier();
        let _ = entry.get_modifier();
        entry.clear_comments();
        entry.clear_whitespaces();
        entry.remove_tokens();
        let mut count = 0;
        entry.for_each_token(&mut |_| count += 1);
        let _ = count;
        let _ = entry.with_modifier(write.clone());
    }

    // The table type container.
    let mut table = TableType::default();
    assert!(table.is_empty());
    table.push_property(TableEntryType::from(property.clone()));
    assert_eq!(table.len(), 1);
    let mut table = table.with_new_property("other", number("string"));
    table = table.with_property(TableEntryType::from(property.clone()));
    // A string key becomes a literal property.
    table = table.with_indexer_type(TableIndexerType::new(number("string"), number("number")));
    // A non-string key installs (and replaces) a real indexer.
    let _ = table.set_indexer_type(TableIndexerType::new(number("number"), number("number")));
    let _ = table.set_indexer_type(TableIndexerType::new(number("number"), number("string")));
    let _ = table.has_indexer_type();
    let _ = table.iter_entries().count();
    let _ = table.iter_mut_entries().count();
    table = table.with_tokens(TableTypeTokens {
        opening_brace: Token::from_content("{"),
        closing_brace: Token::from_content("}"),
        separators: vec![Token::from_content(",")],
    });
    let _ = table.get_tokens();
    let _ = table.mutate_last_token();
    table.clear_comments();
    table.clear_whitespaces();
    let mut count = 0;
    table.for_each_token(&mut |_| count += 1);
    table.remove_tokens();
    let _ = count;
}

#[test]
fn literal_expression_variant_and_token_methods() {
    use r4::nodes::{
        Expression, LiteralExpression, LiteralTable, LiteralTableEntry, LiteralTableFieldEntry,
        NumberExpression, StringExpression, TableTokens, Token,
    };

    // Every LiteralExpression variant converts into an Expression.
    for variant in [
        LiteralExpression::True(None),
        LiteralExpression::False(None),
        LiteralExpression::nil(),
        LiteralExpression::Number("1".parse::<NumberExpression>().expect("number")),
        LiteralExpression::from(StringExpression::from_value("text")),
        LiteralExpression::from(LiteralTable::default()),
    ] {
        let _: Expression = variant.into();
    }
    let _: Expression = Expression::from(LiteralExpression::nil());

    // Build a field entry, then exercise its accessors.
    let mut table = LiteralTable::from_entries(Vec::new());
    table.append_field(Identifier::new("k"), LiteralExpression::nil());
    table.append_array_value(LiteralExpression::from(true));
    let field = match table.iter_entries().next().expect("one entry") {
        LiteralTableEntry::Field(field) => (**field).clone(),
        LiteralTableEntry::Value(_) => panic!("expected a field entry"),
    };
    let mut field: LiteralTableFieldEntry = field;
    assert!(field.get_token().is_none());
    field = field.with_token(Token::from_content("="));
    assert!(field.get_token().is_some());
    field.set_token(Token::from_content("="));
    let _ = field.mutate_token();
    let _ = field.get_field();
    let _ = field.mutate_field();
    let _ = field.get_value();
    let _ = field.mutate_value();

    // Entry enum conversions and token walks.
    let mut entries = vec![
        LiteralTableEntry::from(field.clone()),
        LiteralTableEntry::from_value(LiteralExpression::nil()),
    ];
    for entry in &mut entries {
        entry.clear_comments();
        entry.clear_whitespaces();
        let mut count = 0;
        entry.for_each_token(&mut |_| count += 1);
        let _ = count;
    }

    // Table accessors and tokens.
    let mut table = LiteralTable::from_entries(entries);
    let _ = table.len();
    let _ = table.is_empty();
    table = table.with_entry(LiteralTableEntry::from_value(LiteralExpression::nil()));
    table.append_entry(LiteralTableEntry::from_value(LiteralExpression::from(
        false,
    )));
    let _ = table.iter_entries().count();
    let _ = table.iter_mut_entries().count();
    table = table.with_tokens(TableTokens {
        opening_brace: Token::from_content("{"),
        closing_brace: Token::from_content("}"),
        separators: vec![Token::from_content(",")],
    });
    assert!(table.get_tokens().is_some());
    table.set_tokens(TableTokens {
        opening_brace: Token::from_content("{"),
        closing_brace: Token::from_content("}"),
        separators: Vec::new(),
    });
    let mut count = 0;
    table.for_each_token(&mut |_| count += 1);
    table.clear_comments();
    table.clear_whitespaces();
    table.remove_tokens();
    let _ = count;
}

#[test]
fn interpolated_string_segment_methods() {
    use r4::nodes::{
        InterpolatedStringExpression, InterpolatedStringTokens, InterpolationSegment,
        StringSegment, Token, ValueSegment, ValueSegmentTokens,
    };

    // String segment accessors.
    let mut segment = StringSegment::new("hello").expect("valid segment");
    assert_eq!(segment.get_string_value(), Some("hello"));
    assert!(!segment.is_empty());
    assert_eq!(segment.len(), 5);
    let _ = segment.get_value();
    segment = segment.with_token(Token::from_content("hello"));
    assert!(segment.get_token().is_some());
    segment.set_token(Token::from_content("hello"));
    let _ = format!("{segment:?}");

    // Value segment accessors.
    let mut value = ValueSegment::new(Expression::identifier("a"));
    let _ = value.get_expression();
    let _ = value.mutate_expression();
    value = value.with_tokens(ValueSegmentTokens {
        opening_brace: Token::from_content("{"),
        closing_brace: Token::from_content("}"),
    });
    assert!(value.get_tokens().is_some());
    value.set_tokens(ValueSegmentTokens {
        opening_brace: Token::from_content("{"),
        closing_brace: Token::from_content("}"),
    });

    // Segment conversions.
    let segments: Vec<InterpolationSegment> = vec![
        InterpolationSegment::from(segment.clone()),
        InterpolationSegment::from(value.clone()),
        InterpolationSegment::from("literal"),
        InterpolationSegment::from(&String::from("borrowed")),
        InterpolationSegment::from(String::from("owned")),
    ];

    // Interpolated string expression.
    let mut string = InterpolatedStringExpression::new(segments);
    assert!(!string.is_empty());
    assert_eq!(string.len(), 5);
    string = string.with_segment(StringSegment::from_value("tail"));
    let _ = string.iter_segments().count();
    let _ = string.iter_mut_segments().count();
    string = string.with_tokens(InterpolatedStringTokens {
        opening_tick: Token::from_content("`"),
        closing_tick: Token::from_content("`"),
    });
    assert!(string.get_tokens().is_some());
    string.set_tokens(InterpolatedStringTokens {
        opening_tick: Token::from_content("`"),
        closing_tick: Token::from_content("`"),
    });
    let _ = string.mutate_first_token();
    let _ = string.mutate_last_token();

    let collected: InterpolatedStringExpression =
        vec![InterpolationSegment::from("a")].into_iter().collect();
    let _ = collected;
    let _ = InterpolatedStringExpression::empty();
}

#[test]
fn generic_parameters_with_defaults_methods() {
    use r4::nodes::{
        GenericParameter, GenericParametersWithDefaults, GenericTypePack,
        GenericTypePackWithDefault, TypeVariableWithDefault,
    };

    let variable_default = || TypeVariableWithDefault::new(Identifier::new("T"), number("number"));
    let pack = GenericTypePack::new("P");
    let pack_default =
        || GenericTypePackWithDefault::new(GenericTypePack::new("Q"), TypePack::default());

    // A type variable with a default appends; mixing with a pack is rejected.
    let mut parameters = GenericParametersWithDefaults::from_type_variable("A");
    assert!(parameters.push_type_variable_with_default(variable_default()));
    assert!(parameters.push_type_variable_with_default(variable_default()));
    assert!(!parameters.push_generic_type_pack(pack.clone()));
    assert!(parameters
        .with_type_variable_with_default(variable_default())
        .is_some());

    // A generic type pack appends; mixing with a defaulted variable is rejected.
    let mut packs = GenericParametersWithDefaults::from_type_variable("A");
    assert!(packs.push_generic_type_pack(pack.clone()));
    assert!(packs.push_generic_type_pack(GenericTypePack::new("R")));
    assert!(!packs.push_type_variable_with_default(variable_default()));
    assert!(packs.with_generic_type_pack(pack.clone()).is_some());

    let mixed = GenericParametersWithDefaults::from_type_variable_with_default(variable_default());
    assert!(mixed.with_generic_type_pack(pack.clone()).is_none());

    // Type-pack defaults and the container accessors.
    let mut with_defaults =
        GenericParametersWithDefaults::from_generic_type_pack_with_default(pack_default());
    with_defaults.push_generic_type_pack_with_default(pack_default());
    with_defaults.push_type_variable("Y");
    let _ = with_defaults.len();
    let _ = with_defaults.is_empty();
    let _ = with_defaults.get_tokens();
    with_defaults = with_defaults.with_type_variable("X");
    with_defaults = with_defaults.with_generic_type_pack_with_default(pack_default());
    let _ = with_defaults.get_tokens();
    let _ = GenericParametersWithDefaults::from_generic_type_pack(pack.clone());

    // Conversions into `GenericParameter`.
    let _ = GenericParameter::from(Identifier::new("T"));
    let _ = GenericParameter::from(variable_default());
    let _ = GenericParameter::from(pack);
    let _ = GenericParameter::from(pack_default());
}

#[test]
fn type_last_token_mutation_covers_every_variant() {
    use r4::nodes::*;

    let mut types: Vec<Type> = vec![
        Type::True(None),
        Type::False(None),
        Type::Nil(None),
        Type::String(StringType::new("\"s\"").expect("valid string type")),
        Type::Array(ArrayType::new(number("number"))),
        Type::Table(TableType::default()),
        Type::TypeOf(ExpressionType::new(Expression::identifier("x"))),
        TypeName::new("Base").into(),
        TypeField::new("Mod", TypeName::new("T")).into(),
        FunctionType::new(number("number")).into(),
        OptionalType::new(number("number")).into(),
        IntersectionType::new(number("a"), number("b")).into(),
        UnionType::new(number("a"), number("b")).into(),
        ParentheseType::new(number("number")).into(),
    ];
    for r#type in &mut types {
        let _ = r#type.mutate_last_token();
    }

    // `true`/`false`/`nil` synthesize their keyword token on first mutation and
    // reuse it afterwards.
    for (mut r#type, expected) in [
        (Type::True(None), "true"),
        (Type::False(None), "false"),
        (Type::Nil(None), "nil"),
    ] {
        assert_eq!(
            r#type.mutate_last_token().read("").expect("content token"),
            expected
        );
        assert_eq!(
            r#type.mutate_last_token().read("").expect("content token"),
            expected
        );
    }
}

#[test]
fn type_declaration_token_methods() {
    use r4::nodes::{
        GenericParametersWithDefaults, GenericTypePack, GenericTypePackWithDefault,
        TypeDeclarationStatement, TypePack,
    };

    let mut declaration = TypeDeclarationStatement::new("T", number("number"));
    assert_eq!(declaration.get_name().get_name().as_str(), "T");
    assert!(matches!(declaration.get_type(), Type::Name(_)));
    assert!(declaration.mutate_tokens().is_none());
    declaration.clear_comments();
    declaration.clear_whitespaces();
    declaration.remove_tokens();
    declaration.for_each_token(&mut |_| {});

    // Generic type packs with defaults exercise the delegation arms.
    let parameters = GenericParametersWithDefaults::from_generic_type_pack_with_default(
        GenericTypePackWithDefault::new(GenericTypePack::new("A"), TypePack::default()),
    );
    let mut declaration =
        TypeDeclarationStatement::new("U", number("number")).with_generic_parameters(parameters);
    declaration.clear_comments();
    declaration.clear_whitespaces();
    declaration.remove_tokens();
    let _ = format!("{declaration:?}");
}

#[test]
fn attribute_arguments_methods() {
    use r4::nodes::{
        AttributeArguments, AttributeTupleArguments, LiteralExpression, LiteralTable,
        StringExpression,
    };

    let mut tuple = AttributeTupleArguments::default();
    tuple.push(LiteralExpression::nil());
    let tuple = tuple.with_value(LiteralExpression::from(true));
    assert_eq!(tuple.len(), 2);

    // Removing/adding values keeps the token commas in sync.
    use r4::nodes::{Token, TupleArgumentsTokens};
    let mut tokenful = AttributeTupleArguments::default().with_tokens(TupleArgumentsTokens {
        opening_parenthese: Token::from_content("("),
        closing_parenthese: Token::from_content(")"),
        commas: vec![],
    });
    tokenful.push(LiteralExpression::nil());
    tokenful.insert(0, LiteralExpression::from(true));
    tokenful.push(LiteralExpression::from(false));

    let mut arguments: Vec<AttributeArguments> = vec![
        AttributeArguments::from(tuple),
        AttributeArguments::from(StringExpression::from_value("s")),
        AttributeArguments::from(LiteralTable::default()),
    ];
    assert!(matches!(arguments[0], AttributeArguments::Tuple(_)));
    assert!(matches!(arguments[1], AttributeArguments::String(_)));
    assert!(matches!(arguments[2], AttributeArguments::Table(_)));
    for argument in &mut arguments {
        argument.clear_comments();
        argument.clear_whitespaces();
        argument.remove_tokens();
        let mut count = 0;
        argument.for_each_token(&mut |_| count += 1);
        assert_eq!(count, 0, "tokens removed");
        assert!(!format!("{argument:?}").is_empty());
    }
}

#[test]
fn arguments_conversions_and_token_methods() {
    use r4::nodes::{
        Arguments, Expression, StringExpression, TableExpression, Token, TupleArguments,
        TupleArgumentsTokens,
    };

    let opening_parenthese = || Token::from_content("(");
    let closing_parenthese = || Token::from_content(")");

    // String and table arguments convert to a one-element tuple.
    let string = Arguments::String(StringExpression::from_value("s"));
    assert_eq!(string.clone().to_expressions().len(), 1);
    assert_eq!(TupleArguments::from(string.clone()).len(), 1);
    assert_eq!(string.clone().with_argument(Expression::from(1.0)).len(), 2);

    let table = Arguments::Table(TableExpression::default());
    assert_eq!(table.clone().to_expressions().len(), 1);
    assert_eq!(TupleArguments::from(table.clone()).len(), 1);
    assert_eq!(table.clone().with_argument(Expression::from(1.0)).len(), 2);

    // In-place mutation of a non-tuple converts it first.
    let mut string = string;
    string.push(Expression::from(3.0));
    string.insert(1, Expression::from(4.0));
    let _ = string.len();
    let _ = string.is_empty();
    let _ = string.mutate_last_token();
    let mut table = table;
    table.push(Expression::from(3.0));
    table.insert(1, Expression::from(4.0));

    // Tuple accessors and token passes.
    let mut tuple = TupleArguments::default().with_argument(Expression::from(1.0));
    tuple.push(Expression::from(2.0));
    tuple.insert(0, Expression::from(0.0));
    let _ = tuple.len();
    let _ = tuple.is_empty();
    let _ = tuple.iter_values().count();
    let _ = tuple.iter_mut_values().count();
    let _ = tuple.mutate_last_token();
    let _ = tuple.get_tokens();
    tuple.set_tokens(TupleArgumentsTokens {
        opening_parenthese: opening_parenthese(),
        closing_parenthese: closing_parenthese(),
        commas: Vec::new(),
    });
    tuple.clear_comments();
    tuple.clear_whitespaces();
    tuple.remove_tokens();
    tuple.for_each_token(&mut |_| {});
    let _ = tuple.clone().to_expressions();
    let _ = tuple.with_tokens(TupleArgumentsTokens {
        opening_parenthese: opening_parenthese(),
        closing_parenthese: closing_parenthese(),
        commas: vec![Token::from_content(",")],
    });
    let collected: TupleArguments = vec![Expression::from(1.0)].into_iter().collect();
    let _ = collected;
}

#[test]
fn block_statement_operations() {
    use r4::nodes::{Expression, ReturnStatement};

    let mut block = Parser::default().parse("a()\nb()\nc()").expect("parse");
    assert_eq!(block.statements_len(), 3);
    assert_eq!(block.reverse_iter_statements().count(), 3);
    block.truncate(2);
    assert_eq!(block.statements_len(), 2);
    let replaced = block.replace_last_statement(ReturnStatement::new(vec![Expression::from(1.0)]));
    assert!(replaced.is_none());
    block.clear_identity();
    assert!(block.get_identity().is_none());
    let _ = block.take_statements();
}

#[test]
fn variable_assignment_removal_and_kind_methods() {
    use r4::nodes::{
        AssignmentKind, Expression, Token, TypedIdentifier, VariableAssignment,
        VariableAssignmentTokens,
    };

    let mut assignment = VariableAssignment::new(
        vec![TypedIdentifier::new("a"), TypedIdentifier::new("b")],
        vec![Expression::from(1.0), Expression::from(2.0)],
    );
    assignment.set_tokens(VariableAssignmentTokens {
        keyword: Token::from_content("local"),
        equal: Some(Token::from_content("=")),
        variable_commas: vec![Token::from_content(",")],
        value_commas: vec![Token::from_content(",")],
    });

    assert_eq!(assignment.get_assignment_kind(), AssignmentKind::Local);
    assignment.set_assignment_kind(AssignmentKind::Const);
    assert_eq!(assignment.get_assignment_kind(), AssignmentKind::Const);
    let _ = assignment
        .clone()
        .with_assignment_kind(AssignmentKind::Local);

    assert!(assignment.remove_value(1).is_some());
    assert!(assignment.remove_variable(1).is_some());
    let _ = assignment.remove_value(0);
    assert!(assignment.remove_value(99).is_none());
    assert!(assignment.remove_variable(99).is_none());

    let _ = assignment.last_value();
    let _ = assignment.pop_value();
    assignment.push_value(Expression::nil());
    assignment.push_variable(TypedIdentifier::new("c"));
    let _ = assignment.into_assignments();

    let _ =
        VariableAssignment::from_variable(TypedIdentifier::new("d")).with_value(Expression::nil());
}

#[test]
fn last_statement_token_methods() {
    use r4::nodes::{Expression, LastStatement, ReturnStatement};

    let mut return_statement =
        ReturnStatement::new(vec![Expression::from(1.0), Expression::from(2.0)]);
    let _ = return_statement.mutate_tokens();
    let mut statement = LastStatement::Return(return_statement);
    let _ = statement.mutate_first_token();
    let _ = statement.mutate_last_token();

    let expressions: Vec<Expression> = ReturnStatement::new(vec![Expression::from(1.0)])
        .into_iter_expressions()
        .collect();
    assert_eq!(expressions.len(), 1);

    // `break`/`continue` synthesize their keyword token on first mutation.
    for statement in [LastStatement::new_break(), LastStatement::new_continue()] {
        let mut statement = statement;
        let _ = statement.mutate_first_token();
        let _ = statement.mutate_last_token();
        let _ = statement.mutate_first_token();
        let _ = statement.mutate_last_token();
    }
}

#[test]
fn function_and_intersection_type_methods() {
    use r4::nodes::{
        FunctionArgumentType, FunctionReturnType, FunctionType, GenericTypePack, IntersectionType,
        ParentheseType, TypeName, VariadicTypePack,
    };

    let mut intersection = IntersectionType::new(TypeName::new("A"), TypeName::new("B"));
    let _ = intersection.first_type();
    let _ = intersection.last_type();
    let _ = intersection.has_leading_token();
    intersection.remove_leading_token();
    assert!(!intersection.has_leading_token());
    let _ = intersection.get_token();
    let collected: IntersectionType = vec![TypeName::new("A").into(), TypeName::new("B").into()]
        .into_iter()
        .collect();
    let _ = collected.iter_types().count();

    let _ = FunctionReturnType::Type(Box::new(TypeName::new("A").into())).mutate_last_token();
    let _ = FunctionReturnType::TypePack(Box::default()).mutate_last_token();
    let _ = FunctionReturnType::GenericTypePack(Box::new(GenericTypePack::new("A")))
        .mutate_last_token();
    let _ = FunctionReturnType::VariadicTypePack(VariadicTypePack::new(TypeName::new("A")))
        .mutate_last_token();
    let _ = FunctionReturnType::from(ParentheseType::new(TypeName::new("A")));

    let mut argument = FunctionArgumentType::new(TypeName::new("A"));
    let _ = argument.get_token();
    let _ = argument.mutate_name();

    let mut function = FunctionType::new(TypeName::new("A"));
    function = function.with_named_argument("x", TypeName::new("A"));
    let _ = function;
}

#[test]
fn number_expression_variant_methods() {
    use r4::nodes::{NumberExpression, NumberParsingError, Token};

    let mut hex: NumberExpression = "0xFF".parse().expect("hex number");
    let _ = hex.mutate_token();
    hex.set_uppercase(true);
    hex.set_token(Token::from_content("0xFF"));
    let _ = hex.mutate_token();

    let mut binary: NumberExpression = "0b1010".parse().expect("binary number");
    let _ = binary.mutate_token();
    binary.set_uppercase(true);
    binary.set_token(Token::from_content("0b1010"));
    let _ = binary.mutate_token();

    let mut decimal: NumberExpression = "1.5".parse().expect("decimal number");
    let _ = decimal.mutate_token();
    decimal.set_uppercase(false);

    for number in [hex, binary, decimal] {
        let _ = number.get_token();
        let _ = number.compute_value();
    }

    for error in [
        NumberParsingError::InvalidHexadecimalNumber,
        NumberParsingError::InvalidHexadecimalExponent,
        NumberParsingError::InvalidDecimalNumber,
        NumberParsingError::InvalidDecimalExponent,
        NumberParsingError::InvalidBinaryNumber,
    ] {
        assert!(!error.to_string().is_empty());
    }
}

#[test]
fn replacing_an_existing_indexer_type() {
    use r4::nodes::{
        StringType, TableEntryType, TableIndexerType, TableLiteralPropertyType, TypeName,
    };

    let mut table = TableType::default();
    // Install a real indexer, then set it again (replacing the previous one).
    let _ = table.set_indexer_type(TableIndexerType::new(number("number"), number("number")));
    let removed = table.set_indexer_type(TableIndexerType::new(number("number"), number("string")));
    assert!(removed.is_some());
    assert!(table.has_indexer_type());

    // A string-literal key becomes a literal property instead of an indexer.
    let removed = table.set_indexer_type(TableIndexerType::new(
        StringType::new("\"key\"").expect("valid string type"),
        number("number"),
    ));
    assert!(removed.is_none());

    let literal = TableLiteralPropertyType::new(
        StringType::new("\"key\"").expect("valid string type"),
        number("number"),
    );
    let _ = TableEntryType::from(literal);
    let _ = TypeName::new("unused");
}

#[test]
fn literal_table_conversions() {
    use r4::nodes::{
        Expression, LiteralExpression, LiteralTable, LiteralTableEntry, TableExpression,
    };

    let entry = LiteralTableEntry::from(LiteralExpression::nil());
    assert!(matches!(entry, LiteralTableEntry::Value(_)));

    let table = LiteralTable::default();
    let expression: TableExpression = table.into();
    assert!(expression.is_empty());
    let _ = Expression::from(expression);
}

#[test]
fn expression_conversions_and_last_token_synthesis() {
    use r4::nodes::Expression;

    assert!(matches!(Expression::from(&1.0f64), Expression::Number(_)));
    assert!(matches!(Expression::from(&1i32), Expression::Number(_)));
    assert!(matches!(Expression::from(&1u32), Expression::Number(_)));
    assert!(matches!(
        Expression::from(Option::<Expression>::None),
        Expression::Nil(_)
    ));
    assert!(matches!(
        Expression::from(Some(Expression::from(1.0))),
        Expression::Number(_)
    ));

    for (mut expression, expected) in [
        (Expression::True(None), "true"),
        (Expression::False(None), "false"),
        (Expression::Nil(None), "nil"),
        (Expression::VariableArguments(None), "..."),
    ] {
        assert_eq!(
            expression
                .mutate_last_token()
                .read("")
                .expect("content token"),
            expected
        );
        assert_eq!(
            expression
                .mutate_last_token()
                .read("")
                .expect("content token"),
            expected
        );
    }
}

#[test]
fn table_indexer_modifier_token_clearing() {
    use r4::nodes::{TableIndexTypeTokens, TableIndexerType, TablePropertyModifier, Token};

    let mut indexer = TableIndexerType::new(number("number"), number("number")).with_tokens(
        TableIndexTypeTokens {
            opening_bracket: Token::from_content("["),
            closing_bracket: Token::from_content("]"),
            colon: Token::from_content(":"),
            modifier: Some(Token::from_content("read")),
        },
    );
    indexer.set_modifier(TablePropertyModifier::Write);
    indexer.set_modifier(TablePropertyModifier::Write);
    indexer.set_modifier(TablePropertyModifier::Read);
    indexer.remove_modifier();
    indexer.remove_modifier();
    assert!(indexer.get_tokens().is_some());
}

#[test]
fn block_token_passes_cover_semicolon_lists() {
    let mut block = Parser::default()
        .preserve_tokens()
        .parse("local x = 1; local y = 2; return x;")
        .expect("valid code");

    let has_semicolons = block
        .get_tokens()
        .map(|tokens| tokens.semicolons.iter().any(Option::is_some))
        .unwrap_or(false);
    assert!(
        has_semicolons,
        "the parser must record statement semicolons"
    );

    block.clear_comments();
    block.clear_whitespaces();
    let mut count = 0;
    block.for_each_token(&mut |_| count += 1);
    block.remove_tokens();
    assert!(count > 0);

    // A block's own token struct, including its optional semicolons.
    let mut tokens = r4::nodes::BlockTokens {
        semicolons: vec![Some(Token::from_content(";")), None],
        last_semicolon: Some(Token::from_content(";")),
        final_token: Some(Token::from_content("")),
    };
    tokens.clear_comments();
    tokens.clear_whitespaces();
    let mut token_count = 0;
    tokens.for_each_token(&mut |_| token_count += 1);
    tokens.remove_tokens();
    assert!(token_count > 0);
}

#[test]
fn prefix_conversions_and_token_synthesis() {
    use r4::nodes::{
        Arguments, Expression, FieldExpression, FunctionCall, Identifier, IndexExpression,
        ParentheseExpression, Prefix, TableExpression, TupleArguments, TypeInstantiationExpression,
        TypeName,
    };

    let mut prefix = Prefix::from_name("x");
    let _ = prefix.mutate_last_token();
    let _ = prefix.mutate_last_token();

    let call = FunctionCall::new(
        Prefix::from_name("f"),
        Arguments::Tuple(TupleArguments::default()),
        None,
    );
    let _ = Prefix::from(Expression::from(call));

    let field = FieldExpression::new(Prefix::from_name("a"), Identifier::new("b"));
    let _ = Prefix::from(Expression::from(field.clone()));
    let _ = Prefix::from(field.clone());
    let _ = Prefix::from(Box::new(field));

    let index = IndexExpression::new(Prefix::from_name("a"), Expression::from(1.0));
    let _ = Prefix::from(Expression::from(index.clone()));
    let _ = Prefix::from(index.clone());
    let _ = Prefix::from(Box::new(index));

    let parenthese = ParentheseExpression::new(Expression::from(1.0));
    let _ = Prefix::from(Expression::from(parenthese.clone()));
    let _ = Prefix::from(parenthese);

    let instantiation =
        TypeInstantiationExpression::new(Prefix::from_name("a"), vec![TypeName::new("T").into()]);
    let _ = Prefix::from(Expression::from(instantiation.clone()));
    let _ = Prefix::from(instantiation.clone());
    let _ = Prefix::from(Box::new(instantiation));

    // A non-prefix expression is wrapped in parentheses.
    let _ = Prefix::from(Expression::from(1.0));
    let _ = Prefix::from(Expression::from(TableExpression::default()));
}

#[test]
fn table_entry_from_string_key_and_value() {
    use r4::nodes::{Expression, TableEntry};

    assert!(matches!(
        TableEntry::from_string_key_and_value("valid", Expression::from(1.0)),
        TableEntry::Field(_)
    ));
    assert!(matches!(
        TableEntry::from_string_key_and_value("not a name", Expression::from(1.0)),
        TableEntry::Index(_)
    ));
}

#[test]
fn binary_precedence_and_associativity() {
    use r4::nodes::BinaryOperator::*;

    assert!(Asterisk.precedes(Plus));
    assert!(!Plus.precedes(Asterisk));
    assert!(Caret.precedes(Asterisk));
    assert!(And.precedes(Or));
    assert!(!Or.precedes(And));
    assert!(Equal.precedes(And));

    assert!(Caret.precedes_unary_expression());
    assert!(!Minus.precedes_unary_expression());

    assert_eq!(Caret.to_str(), "^");
    assert_eq!(Concat.to_str(), "..");
    assert_eq!(Plus.to_str(), "+");
    assert_eq!(LowerOrEqualThan.to_str(), "<=");

    for operator in [Caret, Concat] {
        assert!(operator.is_right_associative());
        assert!(!operator.is_left_associative());
    }
    for operator in [
        Plus,
        Minus,
        Asterisk,
        Slash,
        DoubleSlash,
        Percent,
        And,
        Or,
        Equal,
        NotEqual,
        BitwiseAnd,
        BitwiseOr,
        BitwiseXor,
        ShiftLeft,
        ShiftRight,
    ] {
        assert!(operator.is_left_associative());
        assert!(!operator.is_right_associative());
    }
}

#[test]
fn binary_operand_parenthesization_preserves_evaluation_order() {
    use r4::nodes::{BinaryExpression, BinaryOperator, Expression, UnaryExpression, UnaryOperator};

    fn binary(operator: BinaryOperator) -> Expression {
        Expression::from(BinaryExpression::new(
            operator,
            Expression::from(1.0),
            Expression::from(2.0),
        ))
    }
    let unary = || {
        Expression::from(UnaryExpression::new(
            UnaryOperator::Minus,
            Expression::from(1.0),
        ))
    };

    // Left operands.
    assert!(!BinaryOperator::Plus.left_needs_parentheses(&binary(BinaryOperator::Asterisk)));
    assert!(BinaryOperator::Asterisk.left_needs_parentheses(&binary(BinaryOperator::Plus)));
    assert!(!BinaryOperator::Minus.left_needs_parentheses(&binary(BinaryOperator::Minus)));
    assert!(BinaryOperator::Caret.left_needs_parentheses(&binary(BinaryOperator::Caret)));
    assert!(!BinaryOperator::Minus.left_needs_parentheses(&unary()));
    assert!(BinaryOperator::Caret.left_needs_parentheses(&unary()));
    assert!(!BinaryOperator::Plus.left_needs_parentheses(&Expression::from(1.0)));

    // Right operands.
    assert!(!BinaryOperator::Plus.right_needs_parentheses(&binary(BinaryOperator::Asterisk)));
    assert!(BinaryOperator::Asterisk.right_needs_parentheses(&binary(BinaryOperator::Plus)));
    assert!(BinaryOperator::Minus.right_needs_parentheses(&binary(BinaryOperator::Minus)));
    assert!(!BinaryOperator::Caret.right_needs_parentheses(&binary(BinaryOperator::Caret)));
    assert!(BinaryOperator::Caret.right_needs_parentheses(&binary(BinaryOperator::Plus)));
    assert!(!BinaryOperator::Plus.right_needs_parentheses(&unary()));
}

#[test]
fn parenthesization_helpers_handle_if_and_type_cast_operands() {
    use r4::nodes::{
        BinaryExpression, BinaryOperator, Expression, FunctionType, IfExpression,
        TypeCastExpression, TypeName, UnaryExpression, UnaryOperator,
    };

    let number = || TypeName::new("number");
    // An operand that ends in an if-expression needs parentheses.
    let if_expression = Expression::from(IfExpression::new(
        Expression::identifier("a"),
        Expression::from(1.0),
        Expression::from(2.0),
    ));
    assert!(BinaryOperator::Plus.left_needs_parentheses(&if_expression));
    let nested = Expression::from(BinaryExpression::new(
        BinaryOperator::Plus,
        Expression::from(1.0),
        if_expression.clone(),
    ));
    assert!(BinaryOperator::Plus.left_needs_parentheses(&nested));

    // A type cast to an unparameterized function type is parenthesized for `<`.
    let cast = Expression::from(TypeCastExpression::new(
        Expression::from(1.0),
        FunctionType::new(number()),
    ));
    assert!(BinaryOperator::LowerThan.left_needs_parentheses(&cast));
    // A cast to a plain (unparameterized) type name is also parenthesized...
    assert!(
        BinaryOperator::LowerThan.left_needs_parentheses(&Expression::from(
            TypeCastExpression::new(Expression::from(1.0), number())
        ))
    );
    // ...but a parameterized type name is not.
    let parameterized = Expression::from(TypeCastExpression::new(
        Expression::from(1.0),
        TypeName::new("A").with_type_parameters(r4::nodes::TypeParameters::new(number())),
    ));
    assert!(!BinaryOperator::LowerThan.left_needs_parentheses(&parameterized));

    // Unary operands never need right parentheses.
    let unary = Expression::from(UnaryExpression::new(
        UnaryOperator::Minus,
        Expression::from(1.0),
    ));
    assert!(!BinaryOperator::Asterisk.right_needs_parentheses(&unary));
}

#[test]
fn function_assignment_and_statement_methods() {
    use r4::nodes::{
        AssignmentKind, FunctionAssignment, FunctionAssignmentTokens, FunctionBodyTokens,
        FunctionName, FunctionStatement, FunctionVariadicType, GenericTypePack, Token,
    };

    let mut local = FunctionAssignment::from_name("f", Block::default());
    assert!(!local.has_parameters());
    local = local.with_parameter(TypedIdentifier::new("value"));
    assert!(local.has_parameters());
    assert!(local.has_parameter("value"));
    local = local.with_variadic_type(TypeName::new("number"));
    assert!(local.is_variadic());
    assert!(local.has_variadic_type());
    assert!(local.get_variadic_type().is_some());

    let function_body_tokens = FunctionBodyTokens {
        function: Token::from_content("function"),
        opening_parenthese: Token::from_content("("),
        closing_parenthese: Token::from_content(")"),
        end: Token::from_content("end"),
        parameter_commas: Vec::new(),
        variable_arguments: Some(Token::from_content("...")),
        variable_arguments_colon: Some(Token::from_content(":")),
        return_type_colon: Some(Token::from_content(":")),
    };
    local = local.with_tokens(FunctionAssignmentTokens {
        keyword: Token::from_content("local"),
        function_body: function_body_tokens.clone(),
    });
    assert!(local.mutate_tokens().is_some());
    local.set_assignment_kind(AssignmentKind::Const);
    assert_eq!(local.get_assignment_kind(), AssignmentKind::Const);
    local.set_assignment_kind(AssignmentKind::Const);
    local.set_assignment_kind(AssignmentKind::Local);
    local.clear_types();
    assert!(local.get_variadic_type().is_none());
    assert!(local.mutate_tokens().is_some());

    let mut name = FunctionName::from_name("mod");
    assert!(!name.has_method());
    name.set_name(Identifier::new("renamed"));
    assert_eq!(name.get_name().get_name(), "renamed");
    name = name.with_method("method");
    assert!(name.has_method());
    assert!(name.remove_method().is_some());
    assert!(!name.has_method());

    let mut statement = FunctionStatement::new(name, Block::default(), Vec::new(), false);
    assert!(!statement.has_parameters());
    statement = statement.with_parameter(TypedIdentifier::new("value"));
    assert!(statement.has_parameters());
    statement.set_variadic_type(FunctionVariadicType::GenericTypePack(GenericTypePack::new(
        "T",
    )));
    statement.set_tokens(function_body_tokens);
    assert!(statement.mutate_tokens().is_some());
    statement.clear_types();
    statement.clear_attributes();
    assert_eq!(
        statement
            .mutate_first_token()
            .read("")
            .expect("the synthesized function token is readable"),
        "function"
    );
    assert_eq!(
        statement
            .mutate_last_token()
            .read("")
            .expect("the synthesized end token is readable"),
        "end"
    );

    // Removing a method promotes it to a field and inserts `self`; removing a
    // field-only name is a no-op.
    let method_name = statement.get_name().clone().with_method("method");
    *statement.mutate_function_name() = method_name;
    statement.remove_method();
    let name = statement.get_name();
    assert_eq!(name.get_field_names().len(), 1);
    assert!(!name.has_method());
    assert!(statement.has_parameters());
    statement.remove_method();
    assert_eq!(statement.parameters_count(), 2);
    assert_eq!(
        statement
            .iter_parameters()
            .next()
            .expect("the promoted method keeps a self parameter")
            .get_name(),
        "self"
    );
    assert_eq!(statement.get_name().get_field_names().len(), 1);

    let mut defaults = FunctionStatement::from_name("defaults", Block::default());
    assert_eq!(
        defaults
            .mutate_first_token()
            .read("")
            .expect("default function token"),
        "function"
    );
    assert_eq!(
        defaults
            .mutate_last_token()
            .read("")
            .expect("default end token"),
        "end"
    );
    assert!(defaults.get_tokens().is_some());

    let mut default_local = FunctionAssignment::from_name("default_local", Block::default());
    assert_eq!(
        default_local
            .mutate_first_token()
            .read("")
            .expect("default local token"),
        "local"
    );
    assert_eq!(
        default_local
            .mutate_last_token()
            .read("")
            .expect("default local end token"),
        "end"
    );
    assert!(default_local.get_tokens().is_some());
}

#[test]
fn if_and_loop_statement_missing_methods() {
    use r4::nodes::{IfBranch, IfBranchTokens, IfStatement, NumericForStatement, Token};

    let branch = IfBranch::empty(Expression::identifier("condition"));
    assert!(branch.get_block().is_empty());
    let branch = branch.with_tokens(IfBranchTokens {
        elseif: Token::from_content("elseif"),
        then: Token::from_content("then"),
    });
    assert!(branch.get_tokens().is_some());
    let mut branch = branch;
    branch.set_tokens(IfBranchTokens {
        elseif: Token::from_content("elseif"),
        then: Token::from_content("then"),
    });

    let mut statement = IfStatement::new(
        vec![branch],
        Some(Block::from(r4::nodes::ReturnStatement::one(1))),
    );
    assert_eq!(statement.mutate_all_blocks().len(), 2);
    assert!(statement.take_else_block().is_some());
    assert!(statement.get_else_block().is_none());
    assert!(statement.retain_branches_mut(|_| false));
    assert_eq!(statement.iter_branches().count(), 1);
    assert!(!statement.retain_branches_mut(|_| true));
    assert_eq!(
        statement
            .mutate_first_token()
            .read("")
            .expect("synthesized if token"),
        "if"
    );
    assert_eq!(
        statement
            .mutate_last_token()
            .read("")
            .expect("synthesized end token"),
        "end"
    );
    assert!(statement.get_tokens().is_some());

    let mut numeric = NumericForStatement::new(
        TypedIdentifier::new("i"),
        Expression::from(1.0),
        Expression::from(10.0),
        Some(Expression::from(2.0)),
        Block::default(),
    );
    assert!(numeric.mutate_tokens().is_none());
    numeric.set_tokens(r4::nodes::NumericForTokens {
        r#for: Token::from_content("for"),
        equal: Token::from_content("="),
        r#do: Token::from_content("do"),
        end: Token::from_content("end"),
        end_comma: Token::from_content(","),
        step_comma: Some(Token::from_content(",")),
    });
    assert!(numeric.get_tokens().is_some());
    assert!(numeric.mutate_tokens().is_some());
    numeric.clear_types();
    numeric.clear_attributes();
    numeric.set_identifier("j");
    assert_eq!(numeric.get_identifier().get_name(), "j");
    numeric.mutate_identifier().set_name("k");
    assert_eq!(numeric.get_identifier().get_name(), "k");
    assert!(numeric.get_block().is_empty());
    numeric
        .mutate_block()
        .push_statement(VariableAssignment::from_variable("body"));
    assert!(!numeric.get_block().is_empty());
    let mut default_tokens = NumericForStatement::new(
        TypedIdentifier::new("i"),
        Expression::from(1.0),
        Expression::from(10.0),
        None,
        Block::default(),
    );
    assert_eq!(
        default_tokens
            .mutate_first_token()
            .read("")
            .expect("synthesized for token"),
        "for"
    );
    assert_eq!(
        default_tokens
            .mutate_last_token()
            .read("")
            .expect("synthesized for end token"),
        "end"
    );
    assert!(default_tokens.get_tokens().is_some());
}

#[test]
fn array_and_pack_methods() {
    use r4::nodes::{ArrayType, ArrayTypeTokens, TablePropertyModifier, Token, TypePack};

    let mut array = ArrayType::new(number("number")).with_access(TablePropertyModifier::Read);
    assert!(matches!(
        array.get_element_type(),
        Type::Name(name) if name.get_type_name().get_name() == "number"
    ));
    *array.mutate_element_type() = TypeName::new("string").into();
    assert!(matches!(
        array.get_element_type(),
        Type::Name(name) if name.get_type_name().get_name() == "string"
    ));
    array.set_access(TablePropertyModifier::Read);
    array = array.with_tokens(ArrayTypeTokens {
        opening_brace: Token::from_content("{"),
        modifier: Some(Token::from_content("read")),
        closing_brace: Token::from_content("}"),
    });
    array.set_access(TablePropertyModifier::Write);
    assert!(array.get_tokens().unwrap().modifier.is_none());
    array.remove_access();
    assert!(array.get_access().is_none());
    array.set_access(TablePropertyModifier::Read);
    assert!(array.get_access().is_some());
    assert_eq!(
        array
            .mutate_last_token()
            .read("")
            .expect("array closing brace"),
        "}"
    );

    let mut pack: TypePack = vec![number("number"), number("string")]
        .into_iter()
        .collect();
    assert_eq!(pack.len(), 2);
    assert_eq!(pack.iter().count(), 2);
    assert_eq!((&mut pack).into_iter().count(), 2);
    let owned: Vec<Type> = pack.clone().into_iter().collect();
    assert_eq!(owned.len(), 2);
    assert!(pack.get_tokens().is_none());
    assert!(pack.mutate_tokens().is_none());
    assert_eq!(
        pack.mutate_last_token()
            .read("")
            .expect("type pack closing parenthesis"),
        ")"
    );
    assert!(pack.get_tokens().is_some());
}

#[test]
fn string_byte_conversions_and_invalid_long_brackets() {
    use r4::nodes::StringExpression;

    assert_eq!(StringExpression::from_value(*b"ab").get_value(), b"ab");
    let borrowed_slice: &[u8] = b"cd";
    assert_eq!(
        StringExpression::from_value(borrowed_slice).get_value(),
        b"cd"
    );
    assert_eq!(
        StringExpression::from_value(vec![b'e', b'f']).get_value(),
        b"ef"
    );
    let borrowed_array: &[u8; 2] = b"gh";
    assert_eq!(
        StringExpression::from_value(borrowed_array).get_value(),
        b"gh"
    );
    assert!(StringExpression::new("[").is_err());
    assert!(StringExpression::new("[[").is_err());
}

#[test]
fn block_token_maintenance_covers_empty_and_last_statement_paths() {
    use r4::nodes::{Block, BlockTokens, LastStatement, VariableAssignment};

    let mut empty = Block::default();
    let token = empty.mutate_last_token();
    assert!(token.read("").is_ok());
    assert!(empty
        .get_tokens()
        .and_then(|tokens| tokens.final_token.as_ref())
        .is_some());

    let mut with_tokens = Block::default().with_tokens(BlockTokens {
        semicolons: Vec::new(),
        last_semicolon: None,
        final_token: None,
    });
    assert_eq!(
        with_tokens
            .mutate_last_token()
            .read("")
            .expect("synthesized final token"),
        ""
    );
    assert!(with_tokens
        .get_tokens()
        .and_then(|tokens| tokens.final_token.as_ref())
        .is_some());

    let mut pushed = Block::default().with_tokens(BlockTokens {
        semicolons: Vec::new(),
        last_semicolon: None,
        final_token: None,
    });
    pushed.push_statement(VariableAssignment::from_variable("value"));
    assert_eq!(pushed.get_tokens().unwrap().semicolons.len(), 1);

    pushed.insert_statement(0, VariableAssignment::from_variable("first"));
    assert_eq!(pushed.get_tokens().unwrap().semicolons.len(), 2);
    pushed.truncate(1);
    assert_eq!(pushed.get_tokens().unwrap().semicolons.len(), 1);
    pushed.filter_mut_statements(|_| true);
    assert_eq!(pushed.statements_len(), 1);
    pushed.filter_mut_statements(|_| false);
    assert!(pushed.is_empty());

    for (last, expected) in [
        (LastStatement::Break(None), "break"),
        (LastStatement::Continue(None), "continue"),
    ] {
        let mut block = Block::new(Vec::new(), Some(last));
        assert_eq!(
            block
                .mutate_first_token()
                .read("")
                .expect("synthesized last-statement token"),
            expected
        );
    }
}

#[test]
fn argument_conversion_and_type_parameter_iterators_are_observable() {
    use r4::nodes::{
        Arguments, ParentheseType, StringExpression, TableExpression, TypeName, TypeParameter,
        TypeParameters,
    };

    let mut string_arguments = Arguments::String(StringExpression::from_value("text"));
    string_arguments.push(Expression::from(1.0));
    let Arguments::Tuple(tuple) = &string_arguments else {
        panic!("a string argument converts to a tuple when extended");
    };
    assert_eq!(tuple.len(), 2);
    assert!(matches!(
        tuple.iter_values().next(),
        Some(Expression::String(_))
    ));

    let mut table_arguments = Arguments::Table(TableExpression::default());
    table_arguments.insert(0, Expression::from(2.0));
    assert!(matches!(table_arguments, Arguments::Tuple(_)));

    let mut string_arguments = Arguments::String(StringExpression::from_value("text"));
    string_arguments.insert(0, Expression::from(0.0));
    let Arguments::Tuple(tuple) = &string_arguments else {
        panic!("inserting into a string argument must produce a tuple");
    };
    assert_eq!(tuple.len(), 2);
    assert!(matches!(
        tuple.iter_values().next(),
        Some(Expression::Number(_))
    ));

    use r4::nodes::{TupleArguments, TupleArgumentsTokens};
    let mut tuple = TupleArguments::default().with_tokens(TupleArgumentsTokens {
        opening_parenthese: Token::from_content("("),
        closing_parenthese: Token::from_content(")"),
        commas: Vec::new(),
    });
    tuple.push(Expression::from(1.0));
    tuple.push(Expression::from(2.0));
    assert_eq!(tuple.get_tokens().unwrap().commas.len(), 1);
    tuple.insert(0, Expression::from(0.0));
    assert_eq!(tuple.get_tokens().unwrap().commas.len(), 2);

    let mut string_arguments = Arguments::String(StringExpression::from_value("text"));
    assert!(string_arguments.mutate_last_token().read("").is_ok());

    let mut name = TypeName::new("Array").with_type_parameter(TypeName::new("number"));
    name.push_type_parameter(TypeName::new("string"));
    let parameters = name.get_type_parameters().expect("two type parameters");
    assert_eq!(parameters.iter().count(), 2);
    assert_eq!(parameters.into_iter().count(), 2);
    let owned: Vec<TypeParameter> = (*parameters).clone().into_iter().collect();
    assert_eq!(owned.len(), 2);
    let mut mutable_parameters = (*parameters).clone();
    assert_eq!((&mut mutable_parameters).into_iter().count(), 2);

    let mut parameters: TypeParameters = TypeParameters::new(TypeName::new("number"));
    assert_eq!(
        parameters
            .mutate_last_token()
            .read("")
            .expect("closing generic"),
        ">"
    );
    assert_eq!(
        name.mutate_last_token()
            .read("")
            .expect("the type name parameter list ends in `>`"),
        ">"
    );
    let mut simple_name = TypeName::new("number");
    assert_eq!(
        simple_name
            .mutate_last_token()
            .read("")
            .expect("a simple type name keeps its identifier"),
        "number"
    );
    let parenthesized = TypeParameter::from(ParentheseType::new(TypeName::new("number")));
    assert!(matches!(parenthesized, TypeParameter::TypePack(_)));
}

#[test]
fn type_instantiation_nodes_accept_pack_parameters() {
    use r4::nodes::{
        FunctionCall, GenericTypePack, Prefix, TypeInstantiationExpression, TypeName, TypePack,
        TypeParameter, VariadicTypePack,
    };

    let type_pack = TypePack::default().with_type(TypeName::new("number"));
    let variadic = VariadicTypePack::new(TypeName::new("string"));
    let generic = GenericTypePack::new("T");
    let mut instantiation = TypeInstantiationExpression::from_type_parameters(
        Prefix::from_name("f"),
        vec![
            TypeParameter::TypePack(type_pack.clone()),
            TypeParameter::VariadicTypePack(variadic.clone()),
            TypeParameter::GenericTypePack(generic.clone()),
        ],
    );

    assert_eq!(instantiation.types_len(), 3);
    let parameters: Vec<_> = instantiation.iter_types().cloned().collect();
    assert!(matches!(parameters[0], TypeParameter::TypePack(_)));
    assert!(matches!(parameters[1], TypeParameter::VariadicTypePack(_)));
    assert!(matches!(parameters[2], TypeParameter::GenericTypePack(_)));
    assert!(instantiation
        .iter_mut_types()
        .next()
        .is_some_and(|parameter| matches!(parameter, TypeParameter::TypePack(_))));
    assert_eq!(
        instantiation
            .mutate_last_token()
            .read("")
            .expect("closing angle bracket"),
        ">"
    );

    let call = FunctionCall::from_name("obj")
        .with_type_parameter_instantiation_method("method", parameters.clone());
    assert!(call.has_method_type_instantiation());
    assert_eq!(call.get_method_type_instantiation().count(), 3);
    assert_eq!(
        call.iter_mut_method_type_instantiation().count(),
        3,
        "every type parameter is mutable"
    );
    let taken = call
        .clone()
        .take_method_type_instantiation()
        .expect("the method instantiation exists");
    assert_eq!(taken.len(), 3);
    assert!(matches!(taken[0], TypeParameter::TypePack(_)));
}
