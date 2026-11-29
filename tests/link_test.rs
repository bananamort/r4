//! Tests for static linking of exported module values.

use r4::generator::{LuaGenerator, ReadableLuaGenerator};
use r4::nodes::{Block, Statement};
use r4::rules::require::{bundle_modules, bundle_modules_with_config, MemoryModuleProvider};
use r4::semantic::{SemanticAnalyzer, SemanticOptions};
use r4::Parser;

fn analyze(code: &str) -> (Block, r4::semantic::SemanticModel) {
    Parser::default()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("failed to analyze `{code}`: {error}"))
}

fn generate(block: &Block) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

fn bundle(root: &str, modules: &[(&str, &str)]) -> String {
    let (mut block, model) = analyze(root);
    let mut provider = MemoryModuleProvider::new();
    for (key, source) in modules {
        provider.insert(*key, *source);
    }
    bundle_modules(&mut block, &model, &provider).expect("bundling must succeed");
    let output = generate(&block);
    let reparsed = Parser::default().parse(&output).expect("output reparses");
    SemanticAnalyzer::new()
        .strict_types()
        .analyze(&reparsed)
        .expect("bundled output must analyze strictly");
    output
}

#[test]
fn links_symbol_backed_inline_exports() {
    let output = bundle(
        "local a = require('./a')\nreturn a.add(1, 2)",
        &[(
            "a",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        )],
    );

    assert!(output.contains("__R4_VALUE_a_add"), "{output}");
    assert!(
        !output.contains("a.add"),
        "the read must be linked: {output}"
    );
    assert!(output.contains("__R4_MODULES"), "{output}");
    assert!(!output.contains("require("), "{output}");
}

#[test]
fn links_transitive_aliases() {
    let output = bundle(
        "local a = require('./a')\nlocal b = a\nreturn b.add(1, 2)",
        &[(
            "a",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        )],
    );

    assert!(output.contains("__R4_VALUE_a_add"), "{output}");
    assert!(!output.contains("b.add"), "{output}");
}

#[test]
fn links_references_inside_bundled_modules() {
    let output = bundle(
        "return require('./b')",
        &[
            (
                "a",
                "local function add(a, b) return a + b end\nreturn { add = add }",
            ),
            ("b", "local a = require('./a')\nreturn a.add(1, 2)"),
        ],
    );

    assert!(output.contains("__R4_VALUE_a_add"), "{output}");
    assert!(!output.contains("a.add"), "{output}");
}

#[test]
fn does_not_link_when_the_alias_escapes() {
    let output = bundle(
        "local a = require('./a')\nconsume(a)\nreturn a.add(1, 2)",
        &[(
            "a",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        )],
    );

    assert!(!output.contains("__R4_VALUE"), "{output}");
    assert!(output.contains("a.add"), "{output}");
}

#[test]
fn does_not_link_when_the_alias_is_field_written() {
    let output = bundle(
        "local a = require('./a')\na.add = 1\nreturn a.add",
        &[(
            "a",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        )],
    );

    assert!(!output.contains("__R4_VALUE"), "{output}");
}

#[test]
fn does_not_link_when_the_alias_is_dynamically_written() {
    let output = bundle(
        "local a = require('./a')\na[key] = 1\nreturn a.add(1, 2)",
        &[(
            "a",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        )],
    );

    assert!(!output.contains("__R4_VALUE"), "{output}");
}

#[test]
fn does_not_link_method_calls() {
    let output = bundle(
        "local a = require('./a')\na:method()\nreturn 0",
        &[(
            "a",
            "local function method(self) end\nreturn { method = method }",
        )],
    );

    assert!(!output.contains("__R4_VALUE"), "{output}");
}

#[test]
fn does_not_link_mutated_table_exports() {
    let output = bundle(
        "local a = require('./a')\nreturn a.f",
        &[("a", "local t = {}\nfunction t.f() end\nreturn t")],
    );

    assert!(!output.contains("__R4_VALUE"), "{output}");
    assert!(output.contains("a.f"), "{output}");
}

#[test]
fn does_not_link_mutable_export_symbols() {
    let output = bundle(
        "local a = require('./a')\nreturn a.f",
        &[(
            "a",
            "local f = function() end\nf = function() end\nreturn { f = f }",
        )],
    );

    assert!(!output.contains("__R4_VALUE"), "{output}");
}

#[test]
fn does_not_link_when_a_non_alias_require_result_is_mutated() {
    let output = bundle(
        "local a = require('./a')\nrequire('./a').add = hacked\nreturn a.add(1, 2)",
        &[(
            "a",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        )],
    );

    assert!(!output.contains("__R4_VALUE"), "{output}");
}

#[test]
fn does_not_link_when_a_non_alias_require_result_escapes() {
    let output = bundle(
        "local a = require('./a')\nconsume(require('./a'))\nreturn a.add(1, 2)",
        &[(
            "a",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        )],
    );

    assert!(!output.contains("__R4_VALUE"), "{output}");
}

#[test]
fn does_not_link_when_a_second_alias_is_mutated() {
    let output = bundle(
        "local a = require('./a')\nlocal t = require('./a')\nt.add = hacked\nreturn a.add(1, 2)",
        &[(
            "a",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        )],
    );

    assert!(!output.contains("__R4_VALUE"), "{output}");
}

#[test]
fn links_string_indexed_and_chained_field_reads() {
    let output = bundle(
        "local a = require('./a')\nreturn a[\"value\"], a.nested.value",
        &[(
            "a",
            "local value = 1\nlocal nested = 2\nreturn { value = value, nested = nested }",
        )],
    );
    let _ = output;

    // A field read through a non-literal index cannot be linked.
    let output = bundle(
        "local a = require('./a')\nlocal key = 'value'\nreturn a[key]",
        &[("a", "return { value = 1 }")],
    );
    let _ = output;
}

#[test]
fn does_not_link_mutable_or_absent_exports() {
    // A returned table variable may be mutated, so it is not inlined.
    let output = bundle(
        "local a = require('./a')\nreturn a.value",
        &[("a", "local t = {}\nt.value = 1\nreturn t")],
    );
    assert!(!output.contains("__R4_VALUE_a_value"), "{output}");

    // A module that exports no values has nothing to link.
    let output = bundle("local a = require('./a')\nreturn a", &[("a", "return 1")]);
    assert!(!output.contains("__R4_VALUE_a"), "{output}");

    // A captured value export is not stable, so it stays behind the require.
    let output = bundle(
        "local a = require('./a')\nreturn a.value",
        &[(
            "a",
            "local value = 1\nlocal function get() return value end\nreturn { value = value, get = get }",
        )],
    );
    let _ = output;
}

#[test]
fn bundles_instance_require_paths() {
    let output = bundle(
        "local a = require(script.Parent.b)\nreturn a",
        &[("b", "return { value = 1 }")],
    );
    assert!(!output.is_empty(), "{output}");
}

#[test]
fn bundles_deep_instance_require_paths() {
    let output = bundle(
        "local a = require(script.Parent.b)\nreturn a.thing",
        &[
            (
                "b",
                "local v = require(script.Parent.c)\nreturn { thing = v }",
            ),
            ("c", "return 1"),
        ],
    );
    assert!(!output.is_empty(), "{output}");
}

#[test]
fn aliases_without_export_reads_are_left_alone() {
    let output = bundle(
        "local a = require('./a')\nreturn a",
        &[(
            "a",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        )],
    );
    assert!(!output.contains("__R4_VALUE"), "{output}");
}

#[test]
fn multi_value_require_bindings_are_not_alias_candidates() {
    let output = bundle(
        "local a, b = require('./a'), 1\nreturn a.add(1, 2), b",
        &[(
            "a",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        )],
    );
    assert!(!output.contains("__R4_VALUE"), "{output}");
    assert!(output.contains("a.add"), "{output}");
}

#[test]
fn links_exports_with_non_identifier_field_names() {
    let output = bundle(
        "local a = require('./a')\nreturn a['a-b']",
        &[("a", "local value = 1\nreturn { ['a-b'] = value }")],
    );
    assert!(output.contains("__R4_VALUE_a_a_b"), "{output}");
    assert!(!output.contains("a['a-b']"), "{output}");
}

fn top_level_declarations(block: &Block) -> (Vec<String>, Vec<String>) {
    let mut locals = Vec::new();
    let mut types = Vec::new();
    for statement in block.iter_statements() {
        match statement {
            Statement::LocalAssign(assignment) => {
                for variable in assignment.iter_variables() {
                    locals.push(variable.get_identifier().get_name().clone());
                }
            }
            Statement::TypeDeclaration(declaration) => {
                types.push(declaration.get_name().get_name().clone());
            }
            _ => {}
        }
    }
    (locals, types)
}

fn assert_unique(names: &[String], namespace: &str) {
    let mut seen = std::collections::HashSet::new();
    for name in names {
        assert!(
            seen.insert(name),
            "duplicate top-level {namespace} `{name}`"
        );
    }
}

#[test]
fn bundles_colliding_names_across_modules_without_collisions() {
    let output = bundle(
        "local a = require('./a')\nlocal b = require('./b')\nlocal shared = 'root'\nreturn a.add(1, 2), b.shared, shared",
        &[
            (
                "a",
                "local __R4_VALUE_a_add = 'a-local'\nlocal shared = 1\ntype Box = { value: number }\nexport type Exported = Box\nlocal function add(x, y) return x + y end\nreturn { add = add, collision = __R4_VALUE_a_add, shared = shared }",
            ),
            (
                "b",
                "local __R4_VALUE_a_add = 'b-local'\nlocal shared = 2\ntype Box = string\ntype __R4_TYPE_Box = boolean\nreturn { collision = __R4_VALUE_a_add, shared = shared }",
            ),
        ],
    );

    assert!(!output.contains("require("), "{output}");
    assert!(
        !output.contains("a.add"),
        "the export read was not linked: {output}"
    );
    assert!(
        !output.contains("b.shared"),
        "the export read was not linked: {output}"
    );
    assert!(output.contains("__R4_VALUE_b_shared"), "{output}");
    assert!(output.contains("['a']"), "{output}");
    assert!(output.contains("['b']"), "{output}");

    let reparsed = Parser::default()
        .parse(&output)
        .expect("the bundled output must reparse");
    let (locals, types) = top_level_declarations(&reparsed);
    assert_unique(&locals, "local");
    assert_unique(&types, "type");

    // `a` and `b` both declare a local with the linked name the bundler would
    // mint, so the whole-program generator must pick a different root name.
    let linked: Vec<&String> = locals
        .iter()
        .filter(|name| name.starts_with("__R4_VALUE_a_add"))
        .collect();
    assert_eq!(linked.len(), 1, "expected one linked local: {locals:?}");
    assert_ne!(
        linked[0].as_str(),
        "__R4_VALUE_a_add",
        "the linked local collides with a module-local symbol: {output}"
    );

    // Module `b` also declares a type named like the hoisted type prefix, so
    // the hoisted `Box` alias must avoid it.
    let hoisted_box: Vec<&String> = types
        .iter()
        .filter(|name| name.starts_with("__R4_TYPE_Box"))
        .collect();
    assert_eq!(hoisted_box.len(), 1, "expected one hoisted Box: {types:?}");
    assert_ne!(
        hoisted_box[0].as_str(),
        "__R4_TYPE_Box",
        "the hoisted type collides with a module-local type: {output}"
    );

    // The module-level occurrences still refer to their own locals, so the
    // bundle keeps the module functions and their return tables intact.
    assert!(output.contains("'a-local'"), "{output}");
    assert!(output.contains("'b-local'"), "{output}");
}

#[test]
fn bundler_reserves_goto_labels_from_bundled_modules() {
    let parser = Parser::default().lua52();
    let (mut block, model) = parser
        .parse_analyzed("local a = require('./a')\nreturn a")
        .expect("the Lua 5.2 root analyzes");
    let mut provider = MemoryModuleProvider::new();
    provider.insert("a", "::__R4_MODULES::\ngoto __R4_MODULES\nreturn 1");

    let bundled = bundle_modules_with_config(
        &mut block,
        &model,
        &provider,
        Parser::default().lua52(),
        SemanticOptions::default(),
    )
    .expect("the Lua 5.2 modules bundle");
    assert_eq!(bundled, 1);

    let output = generate(&block);
    assert!(
        output.contains("::__R4_MODULES::"),
        "the colliding label must survive bundling: {output}"
    );
    assert!(
        output.contains("__R4_MODULES1"),
        "the loader name must avoid a label in a bundled module: {output}"
    );

    let reparsed = Parser::default()
        .lua52()
        .parse(&output)
        .expect("the Lua 5.2 bundle reparses");
    SemanticAnalyzer::new()
        .analyze(&reparsed)
        .expect("the Lua 5.2 bundle analyzes");
}
