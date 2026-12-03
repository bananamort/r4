//! Soundness and navigation tests for confined table-field renaming.

use r4::generator::{LuaGenerator, ReadableLuaGenerator, TokenBasedLuaGenerator};
use r4::nodes::Block;
use r4::rules::rename::table_fields::{
    rename_table_field, rename_table_field_with_options, rename_table_fields,
    rename_table_fields_with_options, RenameTableFieldError, RenameTableFieldsError,
    TableFieldRenameOptions,
};
use r4::rules::rename::variables::rename_variables;
use r4::rules::Session;
use r4::semantic::{SemanticAnalyzer, SemanticModel, SymbolId, SymbolKind};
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

fn analyze_with_tokens(code: &str) -> (Block, SemanticModel) {
    Parser::default()
        .preserve_tokens()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("failed to analyze `{code}`: {error}"))
}

fn analyze_luau(code: &str) -> (Block, SemanticModel) {
    Parser::default()
        .luau()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("failed to analyze Luau `{code}`: {error}"))
}

fn generate(block: &Block) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

fn generate_tokens(code: &str, block: &Block) -> String {
    let mut generator = TokenBasedLuaGenerator::new(code);
    generator.write_block(block);
    generator.into_string()
}

fn assert_reanalyzes(block: &Block) -> String {
    let output = generate(block);
    let reparsed = parse(&output);
    SemanticAnalyzer::new()
        .analyze(&reparsed)
        .unwrap_or_else(|error| panic!("renamed output must analyze: {error}\n{output}"));
    output
}

fn local_table(model: &SemanticModel, name: &str) -> SymbolId {
    model
        .symbols
        .iter()
        .find(|symbol| symbol.kind == SymbolKind::Local && symbol.name == name)
        .unwrap_or_else(|| panic!("no local table named `{name}`"))
        .id
}

#[test]
fn renames_confined_fields_across_every_direct_syntax_form() {
    let code = r#"
        local t = {
            health = 1,
            ["mana"] = 2,
            "keep",
            fn = function() return 3 end,
        }
        t.health = ((t)).health + 1
        (((t)))["mana"] += 1
        function t.fn() return 3 end
        return ((t)).health, t["mana"], t.fn()
    "#;
    let (mut block, model) = analyze(code);

    let renamed = rename_table_fields(&mut block, &model).expect("the table is confined");

    assert_eq!(renamed, 3, "health, mana and fn");
    let output = assert_reanalyzes(&block);
    for old in ["health", "mana", "fn"] {
        assert!(!output.contains(old), "`{old}` was not renamed:\n{output}");
    }
    assert!(
        output.contains("'keep'") || output.contains("\"keep\""),
        "array values are untouched: {output}"
    );
}

#[test]
fn tables_allocate_short_names_independently() {
    let code = r#"
        local first = { x = 1, y = 2 }
        local second = { p = 3, q = 4 }
        return first.x + first.y, second.p + second.q
    "#;
    let (mut block, model) = analyze(code);

    let renamed = rename_table_fields(&mut block, &model).expect("both tables are confined");

    assert_eq!(renamed, 4);
    let output = assert_reanalyzes(&block);
    for expected in ["first.a", "first.b", "second.a", "second.b"] {
        assert!(output.contains(expected), "missing `{expected}`:\n{output}");
    }
}

#[test]
fn nested_field_chains_only_rename_the_field_owned_by_the_table() {
    let code = r#"
        local t = { nested = { inner = 1 } }
        t.nested.inner = 2
        return t.nested.inner
    "#;
    let (mut block, model) = analyze(code);

    let renamed = rename_table_fields(&mut block, &model).expect("the outer table is confined");

    assert_eq!(renamed, 1, "only `t.nested` is owned by `t`");
    let output = assert_reanalyzes(&block);
    assert!(output.contains("t.a.inner"), "unexpected: {output}");
    assert!(
        !output.contains("t.a.a"),
        "the inner key was rewritten: {output}"
    );
}

#[test]
fn nested_function_names_only_rename_the_first_field() {
    let code = r#"
        local t = { nested = { inner = 0 } }
        function t.nested.inner() return 1 end
        return t.nested.inner
    "#;
    let (mut block, model) = analyze(code);

    let renamed = rename_table_fields(&mut block, &model).expect("the outer table is confined");

    assert_eq!(renamed, 1);
    let output = assert_reanalyzes(&block);
    assert!(
        output.contains("function t.a.inner()"),
        "unexpected: {output}"
    );
}

#[test]
fn method_function_names_are_direct_table_fields_but_method_calls_escape() {
    let code = r#"
        local t = { value = 1 }
        function t:method() return 2 end
        local f = t.method
        return t.value, f
    "#;
    let (mut block, model) = analyze(code);

    let renamed = rename_table_fields(&mut block, &model).expect("the table is confined");

    assert_eq!(renamed, 2);
    let output = assert_reanalyzes(&block);
    assert!(output.contains("function t:"), "unexpected: {output}");
    assert!(!output.contains("method"), "unexpected: {output}");
    assert!(!output.contains("value"), "unexpected: {output}");
}

#[test]
fn invalid_static_string_keys_are_reserved_while_valid_fields_rename() {
    let code = r#"
        local t = { ["foo-bar"] = 1, ["1"] = 2, health = 3 }
        return t["foo-bar"] + t["1"] + t.health
    "#;
    let (mut block, model) = analyze(code);

    let renamed = rename_table_fields(&mut block, &model).expect("the table is confined");

    assert_eq!(renamed, 1, "only the valid identifier field is automatic");
    let output = assert_reanalyzes(&block);
    assert!(output.contains("foo-bar"), "unexpected: {output}");
    assert!(
        output.contains("\"1\"") || output.contains("'1'"),
        "unexpected: {output}"
    );
    assert!(!output.contains("health"), "unexpected: {output}");
    assert!(
        !output.contains("[\"a\"] ="),
        "the generated name must not collide with another key: {output}"
    );
}

#[test]
fn contextual_keywords_remain_valid_table_fields() {
    for field in ["read", "write", "typeof"] {
        let (mut block, model) = analyze("local t = { health = 1 }\nreturn t.health");
        let table = local_table(&model, "t");

        rename_table_field(&mut block, &model, table, "health", field)
            .unwrap_or_else(|error| panic!("`{field}` must remain a valid table field: {error}"));
        let output = assert_reanalyzes(&block);
        assert!(
            output.contains(&format!("return t.{field}")),
            "unexpected output for `{field}`: {output}"
        );
    }
}

#[test]
fn numeric_keys_are_disjoint_and_do_not_block_field_renaming() {
    let code = r#"
        local child = {}
        local t = { [1] = child, unused = 2, keep = 3 }
        t.unused = 4
        return t[1], t.keep
    "#;
    let (mut block, model) = analyze(code);

    let renamed = rename_table_fields(&mut block, &model).expect("the table is confined");

    assert_eq!(renamed, 2, "only the string fields are renamed");
    let output = assert_reanalyzes(&block);
    assert!(output.contains("[1] = child"), "unexpected: {output}");
    assert!(output.contains("t[1]"), "unexpected: {output}");
    assert!(!output.contains("unused"), "unexpected: {output}");
    assert!(!output.contains("keep"), "unexpected: {output}");
}

#[test]
fn static_string_concatenation_keys_are_renamed_as_fields() {
    let code =
        "local t = { [\"hea\" .. \"lth\"] = 1 }\nt[\"hea\" .. \"lth\"] = t[\"hea\" .. \"lth\"] + 1\nreturn t.health";
    let (mut block, model) = analyze(code);

    let renamed = rename_table_fields(&mut block, &model).expect("the table is confined");

    assert_eq!(renamed, 1);
    let output = assert_reanalyzes(&block);
    assert!(!output.contains("health"), "unexpected: {output}");
    assert!(!output.contains("hea"), "unexpected: {output}");
}

#[test]
fn numeric_keys_survive_token_preserving_renaming() {
    let code = r#"local t = {
    -- keep numeric entry
    [1] = "one",
    unused = 2,
}
t.unused = 3
return t[1], t.unused
"#;
    let (mut block, model) = analyze_with_tokens(code);

    let renamed = rename_table_fields(&mut block, &model).expect("the table is confined");

    assert_eq!(renamed, 1);
    let output = generate_tokens(code, &block);
    assert!(
        output.contains("-- keep numeric entry"),
        "unexpected: {output}"
    );
    assert!(output.contains("[1] ="), "unexpected: {output}");
    assert!(output.contains("t[1]"), "unexpected: {output}");
    assert!(!output.contains("unused"), "unexpected: {output}");
}

#[test]
fn a_targeted_rename_can_reach_a_non_identifier_static_key() {
    let code = "local t = { [\"foo-bar\"] = 1 }\nreturn t[\"foo-bar\"]";
    let (mut block, model) = analyze(code);
    let table = local_table(&model, "t");

    rename_table_field(&mut block, &model, table, "foo-bar", "dash")
        .expect("a valid replacement can rename an invalid static key");

    let output = assert_reanalyzes(&block);
    assert!(!output.contains("foo-bar"), "unexpected: {output}");
    assert!(output.contains("dash"), "unexpected: {output}");
}

#[test]
fn token_preservation_keeps_comments_and_trivia() {
    let code = r#"local t = {
    -- keep field comment
    health = 1,
    ["mana"] = 2,
}
-- keep access comment
return t.health + t["mana"]
"#;
    let (mut block, model) = analyze_with_tokens(code);

    rename_table_fields(&mut block, &model).expect("the table is confined");

    let output = generate_tokens(code, &block);
    assert!(
        output.contains("-- keep field comment"),
        "unexpected: {output}"
    );
    assert!(
        output.contains("-- keep access comment"),
        "unexpected: {output}"
    );
    assert!(!output.contains("health"), "unexpected: {output}");
    assert!(!output.contains("mana"), "unexpected: {output}");
}

#[test]
fn luau_compound_access_and_typeof_expressions_are_rewritten() {
    let code = r#"
        local t: any = { health = 1, mana = 2 }
        t.health += 1
        t["mana"] += 2
        local snapshot: typeof(t.health) = t.health
        return snapshot, t.mana
    "#;
    let (mut block, model) = analyze_luau(code);

    let renamed = rename_table_fields(&mut block, &model).expect("the table is confined");

    assert_eq!(renamed, 2);
    let output = generate(&block);
    let reparsed = Parser::default()
        .luau()
        .parse(&output)
        .unwrap_or_else(|error| panic!("renamed Luau output must parse: {error}\n{output}"));
    SemanticAnalyzer::new()
        .with_dialect(r4::Dialect::Luau)
        .analyze(&reparsed)
        .unwrap_or_else(|error| panic!("renamed Luau output must analyze: {error}\n{output}"));
    assert!(
        !output.contains("health"),
        "typeof was not updated: {output}"
    );
    assert!(!output.contains("mana"), "unexpected: {output}");
    assert!(output.contains("typeof(t.a)"), "unexpected: {output}");
}

#[test]
fn every_non_confined_table_is_rejected_without_mutation() {
    for code in [
        "local t = { health = 1 }\nreturn t",
        "local t = { health = 1 }\nprint(t)\nreturn 0",
        "local t = { health = 1 }\nfoo(t)\nreturn 0",
        "local t = { health = 1 }\npairs(t)\nreturn 0",
        "local t = { health = 1 }\nsetmetatable(t, {})\nreturn 0",
        "local t = { health = 1 }\nt:method()\nreturn 0",
        "local t = { health = 1 }\nlocal u = t\nreturn 0",
        "local t = { health = 1 }\nt = { health = 2 }\nreturn t.health",
        "local t = { health = 1 }\nlocal function read() return t.health end\nreturn read",
        "local t = { health = 1 }\nreturn t[key]",
        "local t = { [key] = 1, health = 2 }\nreturn t.health",
        "local t = { health = 1 }\nreturn ((t))[key]",
    ] {
        let (mut block, model) = analyze(code);
        let before = generate(&block);

        assert_eq!(
            rename_table_fields(&mut block, &model).expect("the tree matches the model"),
            0,
            "`{code}` must not be renamed"
        );
        assert_eq!(generate(&block), before, "`{code}` was mutated");

        let table = local_table(&model, "t");
        let error = rename_table_field(&mut block, &model, table, "health", "vitality")
            .expect_err("the targeted pass must reject the table");
        assert_eq!(
            error.code(),
            "rename-table-field/not-confined-table",
            "`{code}` returned {error}"
        );
        assert_eq!(generate(&block), before, "`{code}` was mutated");
    }
}

#[test]
fn targeted_errors_are_typed_and_do_not_mutate() {
    let (mut block, model) = analyze("local t = { health = 1, a = 2 }\nreturn t.health, t.a");
    let table = local_table(&model, "t");
    let before = generate(&block);

    let error = rename_table_field(&mut block, &model, table, "health", "not valid")
        .expect_err("an invalid replacement must fail");
    assert_eq!(error.code(), "rename-table-field/unsupported-identifier");
    assert_eq!(
        error,
        RenameTableFieldError::UnsupportedIdentifier {
            name: "not valid".to_owned()
        }
    );
    assert_eq!(generate(&block), before);

    let error = rename_table_field(&mut block, &model, table, "health", "a")
        .expect_err("the literal key `a` already exists");
    assert_eq!(error.code(), "rename-table-field/conflict");
    assert_eq!(
        error,
        RenameTableFieldError::Conflict {
            name: "a".to_owned()
        }
    );
    assert_eq!(generate(&block), before);

    let error = rename_table_field(&mut block, &model, table, "missing", "vitality")
        .expect_err("the field does not occur");
    assert_eq!(error.code(), "rename-table-field/missing-field");
    assert_eq!(
        error,
        RenameTableFieldError::MissingField {
            field: "missing".to_owned()
        }
    );
    assert_eq!(generate(&block), before);

    let error = rename_table_field(&mut block, &model, SymbolId(9_999), "health", "vitality")
        .expect_err("the symbol is unknown");
    assert_eq!(error, RenameTableFieldError::UnknownSymbol);
    assert_eq!(error.code(), "rename-table-field/unknown-symbol");
    assert_eq!(generate(&block), before);

    for code in [
        "local value = 1\nreturn value",
        "local t = { health = 1 }\nreturn t",
    ] {
        let (mut block, model) = analyze(code);
        let before = generate(&block);
        let symbol = model
            .symbols
            .iter()
            .find(|symbol| symbol.name == "t" || symbol.name == "value")
            .expect("the local must exist")
            .id;
        let error = rename_table_field(&mut block, &model, symbol, "health", "vitality")
            .expect_err("the symbol is not a confined table");
        assert_eq!(error, RenameTableFieldError::NotConfinedTable);
        assert_eq!(generate(&block), before);
    }
}

#[test]
fn targeted_conflicts_include_reads_writes_literals_and_options() {
    for (code, field) in [
        (
            "local t = { health = 1, a = 2 }\nreturn t.health, t.a",
            "health",
        ),
        (
            "local t = { health = 1 }\nt.a = 2\nreturn t.health",
            "health",
        ),
        (
            "local t = { health = 1 }\nreturn t.health, t['a']",
            "health",
        ),
    ] {
        let (mut block, model) = analyze(code);
        let table = local_table(&model, "t");
        let error = rename_table_field(&mut block, &model, table, field, "a")
            .expect_err("`a` is an existing table key");
        assert_eq!(error.code(), "rename-table-field/conflict", "`{code}`");
    }

    let (mut block, model) = analyze("local t = { health = 1 }\nreturn t.health");
    let table = local_table(&model, "t");
    let options = TableFieldRenameOptions {
        reserved_names: vec!["vitality".to_owned()],
    };
    let error =
        rename_table_field_with_options(&mut block, &model, table, "health", "vitality", &options)
            .expect_err("the replacement is reserved");
    assert_eq!(
        error,
        RenameTableFieldError::Conflict {
            name: "vitality".to_owned()
        }
    );

    rename_table_field_with_options(&mut block, &model, table, "health", "hp", &options)
        .expect("a non-reserved replacement is accepted");
    assert!(generate(&block).contains("hp"));
}

#[test]
fn implicit_symbols_are_rejected() {
    let (mut block, model) = analyze("local t = {}\nfunction t:m() return self end\nreturn t.m");
    let implicit = model
        .symbols
        .iter()
        .find(|symbol| symbol.is_implicit())
        .expect("the method receiver is implicit")
        .id;
    let before = generate(&block);

    let error = rename_table_field(&mut block, &model, implicit, "field", "renamed")
        .expect_err("an implicit symbol has no table declaration");
    assert_eq!(error, RenameTableFieldError::ImplicitSymbol);
    assert_eq!(error.code(), "rename-table-field/implicit-symbol");
    assert_eq!(generate(&block), before);
}

#[test]
fn a_stale_model_is_rejected_before_mutation() {
    let (_, model) = analyze("local t = { health = 1 }\nreturn t.health");
    let table = local_table(&model, "t");
    let mut stale = parse("local t = { health = 1 }\nreturn t.health");
    let before = generate(&stale);

    let error = rename_table_field(&mut stale, &model, table, "health", "vitality")
        .expect_err("the tree has no bindings from the model");
    assert_eq!(
        error,
        RenameTableFieldError::UnresolvedIdentifier {
            name: "t".to_owned()
        }
    );
    assert_eq!(error.code(), "rename-table-field/unresolved-identifier");
    assert_eq!(generate(&stale), before);

    let error = rename_table_fields(&mut stale, &model)
        .expect_err("the whole-block pass must also reject the stale tree");
    assert_eq!(
        error,
        RenameTableFieldsError::UnresolvedIdentifier {
            name: "t".to_owned()
        }
    );
    assert_eq!(error.code(), "rename-table-fields/unresolved-identifier");
    assert_eq!(generate(&stale), before);
}

#[test]
fn error_codes_and_messages_are_stable() {
    for (error, code, message) in [
        (
            RenameTableFieldError::UnsupportedIdentifier {
                name: "not valid".to_owned(),
            },
            "rename-table-field/unsupported-identifier",
            "`not valid` is not a valid identifier",
        ),
        (
            RenameTableFieldError::UnknownSymbol,
            "rename-table-field/unknown-symbol",
            "the symbol is not in the model",
        ),
        (
            RenameTableFieldError::ImplicitSymbol,
            "rename-table-field/implicit-symbol",
            "the symbol has no declaration to rename",
        ),
        (
            RenameTableFieldError::NotConfinedTable,
            "rename-table-field/not-confined-table",
            "the symbol is not a confined local table",
        ),
        (
            RenameTableFieldError::MissingField {
                field: "health".to_owned(),
            },
            "rename-table-field/missing-field",
            "the table has no static field named `health`",
        ),
        (
            RenameTableFieldError::Conflict {
                name: "a".to_owned(),
            },
            "rename-table-field/conflict",
            "renaming to `a` would conflict with an existing table key",
        ),
        (
            RenameTableFieldError::UnresolvedIdentifier {
                name: "t".to_owned(),
            },
            "rename-table-field/unresolved-identifier",
            "identifier `t` is not bound in the semantic model",
        ),
    ] {
        assert_eq!(error.code(), code);
        assert_eq!(error.to_string(), message);
    }

    let error = RenameTableFieldsError::UnresolvedIdentifier {
        name: "t".to_owned(),
    };
    assert_eq!(error.code(), "rename-table-fields/unresolved-identifier");
    assert_eq!(
        error.to_string(),
        "identifier `t` is not bound in the semantic model"
    );
}

#[test]
fn generated_names_reserve_caller_options_per_table() {
    let code = "local t = { health = 1, mana = 2 }\nreturn t.health, t.mana";
    let (mut block, model) = analyze(code);
    let options = TableFieldRenameOptions {
        reserved_names: vec!["a".to_owned(), "b".to_owned()],
    };

    let renamed = rename_table_fields_with_options(&mut block, &model, &options)
        .expect("the table is confined");

    assert_eq!(renamed, 2);
    let output = assert_reanalyzes(&block);
    assert!(output.contains("t.c"), "unexpected: {output}");
    assert!(output.contains("t.d"), "unexpected: {output}");
}

#[test]
fn variable_and_table_field_renaming_compose_through_a_session() {
    let code = r#"
        local state = { health = 1, mana = 2 }
        state.health = state.health + 2
        state["mana"] += 3
        local snapshot = state.health
        return snapshot, state["mana"]
    "#;
    let mut session = Session::parse_with(code, Parser::default().preserve_tokens())
        .expect("the program must parse and analyze");

    let variables = session
        .apply_semantic_result(rename_variables)
        .expect("variable renaming must succeed");
    assert!(variables >= 2);
    let fields = session
        .apply_semantic_result(rename_table_fields)
        .expect("table-field renaming must succeed");
    assert_eq!(fields, 2);

    let output = session.generate();
    let reparsed = parse(&output);
    SemanticAnalyzer::new()
        .analyze(&reparsed)
        .unwrap_or_else(|error| panic!("composed output must analyze: {error}\n{output}"));
    assert!(!output.contains("health"), "unexpected: {output}");
    assert!(!output.contains("mana"), "unexpected: {output}");
}
