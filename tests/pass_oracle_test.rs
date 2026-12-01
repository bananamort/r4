//! A metamorphic oracle for every transformation pass.
//!
//! No pass is "covered" by a snapshot alone. Each pass is classified and checked
//! against a property independent of its implementation:
//!
//! * trivia-only passes must leave the tree equivalent to the input
//!   (`is_equivalent_to` ignores trivia, positions and token presence);
//! * every structural pass must produce output that re-parses, re-analyzes and
//!   rebuilds a valid control-flow graph (a lowering pass is not expected to be
//!   structurally equivalent, so re-analysis and CFG validity is the oracle).

use std::collections::HashMap;

use r4::cfg::build_chunk;
use r4::generator::{LuaGenerator, ReadableLuaGenerator};
use r4::nodes::{Block, Expression, FunctionCall, Prefix};
use r4::rules::canonicalize::{self, CallMatcher, InlineError, PropagateConstantsError};
use r4::rules::rename::variables;
use r4::rules::{desugar, formatting, inject};
use r4::semantic::{SemanticAnalyzer, SemanticModel};
use r4::{Dialect, Equivalent, Parser};

/// Valid programs that exercise scopes, captures, loops, control flow, tables,
/// types and interpolation.
const PROGRAMS: &[&str] = &[
    "local a, b = 1, 2\nreturn a + b",
    "local x = 1\ndo local x = 2\nprint(x) end\nreturn x",
    "local x = 1\nlocal function f() return x end\nreturn f()",
    "if a then local x = 1 else local x = 2 end\nreturn x",
    "while a do a = a - 1 end\nreturn a",
    "for i = 1, 10, 2 do if i % 2 == 0 then continue end end\nreturn 1",
    "for k, v in pairs(t) do print(k, v) end\nreturn t",
    "repeat a = a - 1 until a <= 0\nreturn a",
    "local t = { 1, 2, key = 3, [a] = 4 }\nt.key = 5\nreturn t",
    "return `a {b} c {d}`",
    "local value = if a then 1 elseif b then 2 else 3\nreturn value",
    "local x = 1\nx += 2\nx -= 1\nx *= 3\nreturn x",
    "print(a, b, c)",
    "local f = function(x) return x + 1 end\nreturn f(1)",
    "return #t, -a, not b",
    "type T = number\nlocal x: T = 1\nreturn x",
];

/// All dialects that the pass matrix must cover.
const ALL_DIALECTS: [Dialect; 7] = [
    Dialect::Lua51,
    Dialect::Lua52,
    Dialect::Lua53,
    Dialect::Lua54,
    Dialect::LuaJit,
    Dialect::Luau,
    Dialect::Default,
];

/// Programs that are valid in every supported dialect.
const COMMON_PROGRAMS: &[&str] = &[
    "local a, b = 1, 2\nreturn a + b",
    "local x = 1\ndo local x = 2\nprint(x) end\nreturn x",
    "local x = 1\nlocal function f() return x end\nreturn f()",
    "if a then local x = 1 else local x = 2 end\nreturn x",
    "local t = { 1, 2, key = 3, [a] = 4 }\nt.key = 5\nreturn t",
    "local function bump(value) return value + 1 end\nreturn bump(1)",
    "local choose = 1\nlocal f\nif choose == 1 then\n    f = function(x) return x + 1 end\nelse\n    f = function(x) return x + 1 end\nend\nreturn f(1)",
    "local t = {}\nfunction t:m(x) return x end\nreturn t:m(1)",
    "local function keep(n) return n < 2 end\nlocal n = 0\nwhile keep(n) do n = n + 1 end\nrepeat n = n - 1 until keep(n) or n <= 0\nreturn n",
    "local integer = 1\nlocal float_value = 1.0\nreturn integer + 1, float_value + 1",
    "local t = {}\nt.dead = 1\nreturn 0",
    "local unused\ndo local function helper(x) return x + 1 end\nfunction unused(a) return helper(a) end end\nreturn 0",
    "local t = {}\nfunction t.dead() end\nfunction t:dead_method() end\nreturn 0",
    "assert(true)\nreturn math.sqrt(4)",
];

/// Programs that require Lua 5.2+ goto/labels.
const GOTO_PROGRAMS: &[&str] = &[
    "local function keep(n) return n < 2 end\nlocal n = 0\nwhile keep(n) do\n    n = n + 1\n    if n < 2 then goto continue end\n    ::continue::\nend\nreturn n",
    "local function bump(value) return value + 1 end\ngoto done\nprint(bump(1))\n::done::\nreturn 0",
];

/// Programs that exercise Lua 5.3/5.4 integer and float values.
const INTEGER_FLOAT_PROGRAMS: &[&str] = &[
    "local integer = 1\nlocal float_value = 1.0\nlocal q = 5 // 2\nlocal bit = 1 << 2\nreturn integer + 2, float_value + 2.0, q, bit",
];

/// Programs that exercise Lua 5.4 local attributes.
const LUA54_PROGRAMS: &[&str] = &["local x <const> = 1\nreturn x + 1"];

/// A program that exercises Luau types, if-expressions, compound assignment,
/// interpolation, method definitions and continue.
const LUAU_PROGRAMS: &[&str] = &[
    "type Number = number\nlocal x: Number = 1\nlocal value = if x > 0 then 1 else 2\nx += 1\nlocal q = x // 2\nlocal function add(a: number, b: number): number\n    return a + b\nend\nlocal t = {}\nfunction t:m(v: number): number\n    return v + x\nend\nlocal text = `value {value}`\ndebug.profilebegin(\"loop\")\nwhile x < 3 do\n    x += 1\n    if x == 2 then\n        continue\n    end\nend\nreturn add(value, x), t:m(value), text, q",
];

fn dialect_programs(dialect: Dialect) -> Vec<&'static str> {
    let mut programs = COMMON_PROGRAMS.to_vec();
    match dialect {
        Dialect::Lua51 | Dialect::Default => {}
        Dialect::Lua52 | Dialect::LuaJit => {
            programs.extend_from_slice(GOTO_PROGRAMS);
        }
        Dialect::Lua53 => {
            programs.extend_from_slice(GOTO_PROGRAMS);
            programs.extend_from_slice(INTEGER_FLOAT_PROGRAMS);
        }
        Dialect::Lua54 => {
            programs.extend_from_slice(GOTO_PROGRAMS);
            programs.extend_from_slice(INTEGER_FLOAT_PROGRAMS);
            programs.extend_from_slice(LUA54_PROGRAMS);
        }
        Dialect::Luau => {
            programs.extend_from_slice(LUAU_PROGRAMS);
        }
    }
    programs
}

/// A matcher for the remove-call-matches matrix entry. It removes direct
/// global `assert` calls; the common corpus contains one such statement.
struct RemoveAssert;

impl CallMatcher for RemoveAssert {
    fn matches(&self, call: &FunctionCall, model: &SemanticModel) -> bool {
        let Prefix::Identifier(identifier) = call.get_prefix() else {
            return false;
        };
        canonicalize::identifier_resolves_to_global(model, identifier, "assert")
    }

    fn compute_result(
        &self,
        _call: &FunctionCall,
        _reserved: &HashMap<&'static str, String>,
    ) -> Option<Expression> {
        None
    }
}

/// A pass whose output must be structurally equivalent to the input.
macro_rules! check_equivalent_pass {
    ($name:expr, $code:expr, $pass:expr) => {{
        let name = $name;
        let code = $code;
        let original = Parser::default()
            .preserve_tokens()
            .parse(code)
            .unwrap_or_else(|error| panic!("failed to parse `{code}`: {error}"));
        let mut block = original.clone();
        ($pass)(&mut block);
        assert!(
            original.is_equivalent_to(&block),
            "`{name}` changed the tree of `{code}`"
        );

        let output = render(&block);
        Parser::default()
            .parse(&output)
            .unwrap_or_else(|error| panic!("`{name}` output of `{code}` does not parse: {error}"));
    }};
}

/// A structural pass: it must succeed on valid input and its output must
/// re-parse, re-analyze and rebuild a valid CFG.
macro_rules! check_structural_pass {
    ($name:expr, $code:expr, $pass:expr) => {{
        let name = $name;
        let code = $code;
        let mut block = parse(code);
        let model = analyze(&block);
        ensure_ok(($pass)(&mut block, &model), name, code);
        assert_output_valid(name, code, &block);
    }};
}

fn parse(code: &str) -> Block {
    Parser::default()
        .parse(code)
        .unwrap_or_else(|error| panic!("failed to parse `{code}`: {error}"))
}

fn analyze(block: &Block) -> SemanticModel {
    SemanticAnalyzer::new()
        .analyze(block)
        .unwrap_or_else(|error| panic!("failed to analyze a program: {error}"))
}

fn render(block: &Block) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

fn assert_output_valid(pass: &str, code: &str, block: &Block) {
    let output = render(block);
    let reparsed = Parser::default().parse(&output).unwrap_or_else(|error| {
        panic!("`{pass}` output of `{code}` does not parse: {error}\n{output}")
    });
    let model = SemanticAnalyzer::new()
        .analyze(&reparsed)
        .unwrap_or_else(|error| {
            panic!("`{pass}` output of `{code}` does not analyze: {error}\n{output}")
        });
    let cfg = build_chunk(&reparsed, &model).unwrap_or_else(|error| {
        panic!("`{pass}` output of `{code}` does not lower: {error}\n{output}")
    });
    cfg.verify_invariants().unwrap_or_else(|error| {
        panic!("`{pass}` output of `{code}` has an invalid CFG: {error:?}\n{output}")
    });
}

fn parse_with_dialect(code: &str, dialect: Dialect) -> Block {
    Parser::default()
        .dialect(dialect)
        .parse(code)
        .unwrap_or_else(|error| panic!("failed to parse `{code}` as {dialect:?}: {error}"))
}

fn analyze_with_dialect(block: &Block, dialect: Dialect) -> SemanticModel {
    SemanticAnalyzer::new()
        .with_dialect(dialect)
        .analyze(block)
        .unwrap_or_else(|error| panic!("failed to analyze as {dialect:?}: {error}"))
}

fn assert_output_valid_with_dialect(pass: &str, code: &str, block: &Block, dialect: Dialect) {
    let output = render(block);
    let reparsed = Parser::default()
        .dialect(dialect)
        .parse(&output)
        .unwrap_or_else(|error| {
            panic!("`{pass}` output of `{code}` does not parse as {dialect:?}: {error}\n{output}")
        });
    let model = analyze_with_dialect(&reparsed, dialect);
    let cfg = build_chunk(&reparsed, &model).unwrap_or_else(|error| {
        panic!("`{pass}` output of `{code}` does not lower as {dialect:?}: {error}\n{output}")
    });
    cfg.verify_invariants().unwrap_or_else(|error| {
        panic!("`{pass}` output of `{code}` has an invalid CFG as {dialect:?}: {error:?}\n{output}")
    });
}

fn check_structural_pass_in_dialect<T: Outcome, F>(
    name: &str,
    dialect: Dialect,
    code: &str,
    pass: F,
) where
    F: FnOnce(&mut Block, &SemanticModel) -> T,
{
    let mut block = parse_with_dialect(code, dialect);
    let model = analyze_with_dialect(&block, dialect);
    ensure_ok(pass(&mut block, &model), name, code);
    assert_output_valid_with_dialect(name, code, &block, dialect);
}

fn ensure_ok<T: Outcome>(result: T, pass: &str, code: &str) {
    result.ensure_ok(pass, code);
}

trait Outcome {
    fn ensure_ok(self, pass: &str, code: &str);
}

impl Outcome for () {
    fn ensure_ok(self, _pass: &str, _code: &str) {}
}

impl Outcome for usize {
    fn ensure_ok(self, _pass: &str, _code: &str) {}
}

impl<T, E: std::fmt::Display> Outcome for Result<T, E> {
    fn ensure_ok(self, pass: &str, code: &str) {
        if let Err(error) = self {
            panic!("`{pass}` failed on valid input `{code}`: {error}");
        }
    }
}

#[test]
fn trivia_only_passes_preserve_the_tree() {
    for code in PROGRAMS {
        check_equivalent_pass!("remove_comments", code, |block: &mut Block| {
            formatting::remove_comments(block)
        });
        check_equivalent_pass!("remove_spaces", code, |block: &mut Block| {
            formatting::remove_spaces(block)
        });
        check_equivalent_pass!("shift_token_line", code, |block: &mut Block| {
            formatting::shift_token_line(block, 1)
        });
        check_equivalent_pass!("append_text_comment", code, |block: &mut Block| {
            formatting::append_text_comment(block, "note", formatting::AppendLocation::End)
        });
    }
}

#[test]
fn canonicalize_passes_produce_valid_output() {
    for dialect in ALL_DIALECTS {
        for code in dialect_programs(dialect) {
            check_structural_pass_in_dialect(
                "convert_index_to_field",
                dialect,
                code,
                canonicalize::convert_index_to_field,
            );
            check_structural_pass_in_dialect(
                "convert_square_root_call",
                dialect,
                code,
                canonicalize::convert_square_root_call,
            );
            check_structural_pass_in_dialect(
                "remove_nil_declarations",
                dialect,
                code,
                canonicalize::remove_nil_declarations,
            );
            check_structural_pass_in_dialect(
                "remove_empty_do",
                dialect,
                code,
                canonicalize::remove_empty_do,
            );
            check_structural_pass_in_dialect(
                "remove_call_parens",
                dialect,
                code,
                canonicalize::remove_call_parens,
            );
            check_structural_pass_in_dialect(
                "compute_expression",
                dialect,
                code,
                canonicalize::compute_expression,
            );
            check_structural_pass_in_dialect(
                "remove_assertions",
                dialect,
                code,
                canonicalize::remove_assertions,
            );
            check_structural_pass_in_dialect(
                "remove_debug_profiling",
                dialect,
                code,
                canonicalize::remove_debug_profiling,
            );
            check_structural_pass_in_dialect(
                "remove_unused_variables",
                dialect,
                code,
                canonicalize::remove_unused_variables,
            );
            check_structural_pass_in_dialect(
                "remove_unused_labels",
                dialect,
                code,
                canonicalize::remove_unused_labels,
            );
            check_structural_pass_in_dialect(
                "remove_dead_stores",
                dialect,
                code,
                canonicalize::remove_dead_stores,
            );
            check_structural_pass_in_dialect(
                "remove_dead_table_stores",
                dialect,
                code,
                canonicalize::remove_dead_table_stores,
            );
            check_structural_pass_in_dialect(
                "remove_unreachable_code",
                dialect,
                code,
                canonicalize::remove_unreachable_code,
            );
            check_structural_pass_in_dialect(
                "group_local",
                dialect,
                code,
                canonicalize::group_local,
            );
            check_structural_pass_in_dialect(
                "hoist_loop_invariants",
                dialect,
                code,
                canonicalize::hoist_loop_invariants,
            );
            check_structural_pass_in_dialect(
                "inline_local_functions",
                dialect,
                code,
                canonicalize::inline_local_functions,
            );
            check_structural_pass_in_dialect(
                "propagate_constants",
                dialect,
                code,
                canonicalize::propagate_constants,
            );
            check_structural_pass_in_dialect(
                "remove_call_matches",
                dialect,
                code,
                |block, model| canonicalize::remove_call_matches(block, model, &RemoveAssert),
            );
        }
    }
}

#[test]
fn remaining_canonicalize_passes_make_observed_progress() {
    let (mut block, model) = prepare_dialect("return t[\"foo\"]", Dialect::Default);
    canonicalize::convert_index_to_field(&mut block, &model);
    assert!(render(&block).contains("t.foo"));

    let (mut block, model) = prepare_dialect("local x, y = 1, nil", Dialect::Default);
    canonicalize::remove_nil_declarations(&mut block, &model);
    let output = render(&block);
    assert!(!output.contains(", nil"), "unexpected: {output}");

    let (mut block, model) = prepare_dialect("do end\nreturn 0", Dialect::Default);
    canonicalize::remove_empty_do(&mut block, &model);
    let output = render(&block);
    assert!(!output.contains("do end"), "unexpected: {output}");

    let (mut block, model) = prepare_dialect("f(\"hello\")", Dialect::Default);
    canonicalize::remove_call_parens(&mut block, &model);
    let output = render(&block);
    assert!(!output.contains("f(\"hello\")"), "unexpected: {output}");

    let (mut block, model) = prepare_dialect("return 1 + 2", Dialect::Default);
    canonicalize::compute_expression(&mut block, &model);
    assert!(render(&block).contains("return 3"));

    let (mut block, model) = prepare_dialect("assert(true)\nreturn 1", Dialect::Default);
    let removed = canonicalize::remove_assertions(&mut block, &model);
    assert_eq!(removed, 1);
    assert!(!render(&block).contains("assert"));

    let (mut block, model) = prepare_dialect("debug.profilebegin('x')\nreturn 1", Dialect::Luau);
    let removed = canonicalize::remove_debug_profiling(&mut block, &model);
    assert_eq!(removed, 1);
    assert!(!render(&block).contains("profilebegin"));

    let (mut block, model) = prepare_dialect("local unused = 1\nreturn 2", Dialect::Default);
    let removed = canonicalize::remove_unused_variables(&mut block, &model)
        .expect("unused-variable removal must succeed");
    assert_eq!(removed, 1);
    assert!(!render(&block).contains("unused"));

    let (mut block, model) = prepare_dialect("::unused::\nreturn 1", Dialect::Lua52);
    let removed = canonicalize::remove_unused_labels(&mut block, &model)
        .expect("unused-label removal must succeed");
    assert_eq!(removed, 1);
    assert!(!render(&block).contains("unused"));

    let (mut block, model) = prepare_dialect("local x\nx = 1\nx = 2\nreturn x", Dialect::Default);
    let removed = canonicalize::remove_dead_stores(&mut block, &model)
        .expect("dead-store removal must succeed");
    assert_eq!(removed, 1);
    assert!(!render(&block).contains("x = 1"));

    let (mut block, model) = prepare_dialect(
        "local enabled = false\nif enabled then dead() else live() end",
        Dialect::Default,
    );
    let removed = canonicalize::remove_unreachable_code(&mut block, &model)
        .expect("unreachable-code removal must succeed");
    assert!(removed > 0);
    let output = render(&block);
    assert!(
        !output.contains("dead()") && output.contains("live()"),
        "unexpected: {output}"
    );

    let (mut block, model) = prepare_dialect(
        "local base = 1\nwhile condition do\n    local offset = base\n    use(offset)\nend",
        Dialect::Default,
    );
    let hoisted = canonicalize::hoist_loop_invariants(&mut block, &model)
        .expect("loop-invariant hoisting must succeed");
    assert!(hoisted > 0);
    let output = render(&block);
    let declaration = output
        .find("= base")
        .expect("the invariant must be declared");
    let loop_start = output.find("while").expect("the loop must remain");
    assert!(
        declaration < loop_start,
        "the invariant was not hoisted: {output}"
    );

    let (mut block, model) = prepare_dialect("local a = 1\nlocal b = 2", Dialect::Default);
    canonicalize::group_local(&mut block, &model);
    assert!(render(&block).contains("local a, b = 1, 2"));
}

fn prepare_dialect(code: &str, dialect: Dialect) -> (Block, SemanticModel) {
    let block = parse_with_dialect(code, dialect);
    let model = analyze_with_dialect(&block, dialect);
    (block, model)
}

#[test]
fn canonicalize_passes_optimize_nested_runtime_functions() {
    let (mut block, model) = prepare_dialect(
        "local function f()\n    local x\n    x = 1\n    x = 2\n    return x\nend\nreturn f",
        Dialect::Default,
    );
    let removed = canonicalize::remove_dead_stores(&mut block, &model)
        .expect("nested dead-store removal must succeed");
    assert!(
        removed > 0,
        "dead store inside a local function was skipped"
    );

    let (mut block, model) = prepare_dialect(
        "local function f()\n    do return 1 end\n    dead()\nend\nreturn f",
        Dialect::Default,
    );
    let removed = canonicalize::remove_unreachable_code(&mut block, &model)
        .expect("nested unreachable-code removal must succeed");
    assert!(
        removed > 0,
        "unreachable code inside a function was skipped"
    );

    let (mut block, model) = prepare_dialect(
        "local function f(flag)\n    local k = 1\n    if flag then\n        return k\n    end\n    return 0\nend\nreturn f",
        Dialect::Default,
    );
    let replaced = canonicalize::propagate_constants(&mut block, &model)
        .expect("nested constant propagation must succeed");
    assert!(replaced > 0, "a nested branch return was not propagated");

    let (mut block, model) = prepare_dialect(
        "local function f(base)\n    while condition do\n        local x = base\n        use(x)\n    end\nend\nreturn f",
        Dialect::Default,
    );
    let hoisted = canonicalize::hoist_loop_invariants(&mut block, &model)
        .expect("nested loop-invariant hoisting must succeed");
    assert!(hoisted > 0, "a loop inside a function was skipped");
}

#[test]
fn canonicalize_passes_make_observed_progress() {
    for dialect in ALL_DIALECTS {
        let (mut block, model) = prepare_dialect(
            "local function bump(value)\n    return value + 1\nend\nreturn bump(1)",
            dialect,
        );
        let inlined = canonicalize::inline_local_functions(&mut block, &model)
            .expect("inlining a local function must succeed");
        assert!(inlined > 0, "{dialect:?}: no function was inlined");
        let output = render(&block);
        assert!(
            !output.contains("return bump(1)"),
            "{dialect:?}: inline did not replace the call:\n{output}"
        );

        let (mut block, model) =
            prepare_dialect("local value = \"x\"\nprint(value)\nreturn 0", dialect);
        let replaced = canonicalize::propagate_constants(&mut block, &model)
            .expect("constant propagation must succeed");
        assert!(replaced > 0, "{dialect:?}: no constant was propagated");
        let output = render(&block);
        assert!(
            !output.contains("print(value)"),
            "{dialect:?}: constant propagation did not replace the read:\n{output}"
        );
    }

    for dialect in ALL_DIALECTS {
        let (mut block, model) = prepare_dialect(
            "local choose = 1\nlocal f\nif choose == 1 then\n    f = function(x) return x + 1 end\nelse\n    f = function(x) return x + 1 end\nend\nreturn f(1)",
            dialect,
        );
        let inlined = canonicalize::inline_local_functions(&mut block, &model)
            .expect("conditional function inlining must succeed");
        assert!(
            inlined > 0,
            "{dialect:?}: conditional function was not inlined"
        );
        assert!(
            !render(&block).contains("return f(1)"),
            "{dialect:?}: conditional function call survived"
        );

        let (mut block, model) = prepare_dialect(
            "local function argument()\n    return 1\nend\nreturn ({ m = function(self, value) return value end }):m(argument())",
            dialect,
        );
        let inlined = canonicalize::inline_local_functions(&mut block, &model)
            .expect("method-call rewriting must succeed");
        assert!(inlined > 0, "{dialect:?}: method argument was not inlined");
        assert!(
            !render(&block).contains("m(argument())"),
            "{dialect:?}: method argument call survived"
        );

        let (mut block, model) = prepare_dialect(
            "local function keep(n)\n    return n < 1\nend\nlocal n = 0\nwhile keep(n) do\n    n = n + 1\nend\nrepeat\n    n = n - 1\nuntil keep(n) or n <= 0\nreturn n",
            dialect,
        );
        let inlined = canonicalize::inline_local_functions(&mut block, &model)
            .expect("loop-condition inlining must succeed");
        assert!(inlined > 0, "{dialect:?}: loop conditions were not inlined");
        let output = render(&block);
        assert!(
            !output.contains("while keep(") && !output.contains("until keep("),
            "{dialect:?}: loop condition calls survived:\n{output}"
        );
    }

    for dialect in [Dialect::Lua53, Dialect::Lua54] {
        let (mut block, model) = prepare_dialect(
            "local integer = 1\nlocal float_value = 1.0\nprint(integer + 1, float_value + 1)\nreturn 0",
            dialect,
        );
        let replaced = canonicalize::propagate_constants(&mut block, &model)
            .expect("integer/float propagation must succeed");
        assert!(
            replaced > 0,
            "{dialect:?}: no integer/float constant was propagated"
        );
        let output = render(&block);
        assert!(
            !output.contains("integer + 1") && !output.contains("float_value + 1"),
            "{dialect:?}: integer/float reads were not propagated:\n{output}"
        );
        assert!(
            output.contains("1 + 1") && output.contains("1.0 + 1"),
            "{dialect:?}: integer and float literals must keep their subtypes:\n{output}"
        );
    }

    let (mut block, model) = prepare_dialect("assert(true)\nreturn 0", Dialect::Default);
    let removed = canonicalize::remove_call_matches(&mut block, &model, &RemoveAssert);
    assert_eq!(removed, 1, "remove_call_matches did not match assert");
    let output = render(&block);
    assert!(
        !output.contains("assert"),
        "remove_call_matches left the call:\n{output}"
    );

    let (mut block, model) =
        prepare_dialect("local t = {}\nt.dead = 1\nreturn 0", Dialect::Default);
    let removed = canonicalize::remove_dead_table_stores(&mut block, &model);
    assert_eq!(removed, 1, "remove_dead_table_stores did not match");
    let output = render(&block);
    assert!(
        !output.contains("t.dead"),
        "remove_dead_table_stores left the store:\n{output}"
    );

    let (mut block, model) = prepare_dialect("return math.sqrt(4)", Dialect::Default);
    canonicalize::convert_square_root_call(&mut block, &model);
    let output = render(&block);
    assert!(
        !output.contains("math.sqrt"),
        "convert_square_root_call left the call:\n{output}"
    );
}

#[test]
fn typed_canonicalize_passes_fail_fast_on_malformed_state() {
    let block = parse("local function f()\n    return 1\nend\nreturn f()");
    let _model = analyze(&block);
    let other = parse("return 0");
    let other_model = analyze(&other);

    let mut malformed = block.clone();
    let error = canonicalize::inline_local_functions(&mut malformed, &other_model)
        .expect_err("a foreign model must be rejected");
    assert!(
        matches!(error, InlineError::Scope(_)),
        "unexpected inline error: {error:?}"
    );

    let break_block = parse("break");
    let break_model = analyze(&break_block);
    let mut break_block = break_block;
    let error = canonicalize::propagate_constants(&mut break_block, &break_model)
        .expect_err("break outside a loop must fail");
    assert!(
        matches!(error, PropagateConstantsError::Cfg(_)),
        "unexpected propagation error: {error:?}"
    );
}

#[test]
fn desugar_passes_produce_valid_output() {
    for code in PROGRAMS {
        check_structural_pass!("remove_types", code, |block: &mut Block, model| {
            desugar::remove_types(block, model)
        });
        check_structural_pass!(
            "remove_compound_assign",
            code,
            |block: &mut Block, model| { desugar::remove_compound_assign(block, model) }
        );
        check_structural_pass!("remove_if_expression", code, |block: &mut Block, model| {
            desugar::remove_if_expression(block, model)
        });
        check_structural_pass!(
            "remove_interpolated_string",
            code,
            |block: &mut Block, model| { desugar::remove_interpolated_string(block, model) }
        );
        check_structural_pass!("remove_floor_division", code, |block: &mut Block, model| {
            desugar::remove_floor_division(block, model)
        });
        check_structural_pass!("remove_continue", code, |block: &mut Block, model| {
            desugar::remove_continue(block, model)
        });
        check_structural_pass!("convert_luau_number", code, |block: &mut Block, model| {
            desugar::convert_luau_number(block, model)
        });
        check_structural_pass!("remove_method_call", code, |block: &mut Block, model| {
            desugar::remove_method_call(block, model)
        });
        check_structural_pass!("make_assignment_local", code, |block: &mut Block, model| {
            desugar::make_assignment_local(block, model)
        });
        check_structural_pass!("remove_attribute", code, |block: &mut Block, model| {
            desugar::remove_attribute(block, model)
        });
        check_structural_pass!(
            "remove_method_definition",
            code,
            |block: &mut Block, model| { desugar::remove_method_definition(block, model) }
        );
        check_structural_pass!(
            "convert_function_to_assignment",
            code,
            |block: &mut Block, model| { desugar::convert_function_to_assignment(block, model) }
        );
        check_structural_pass!(
            "convert_local_function_to_assignment",
            code,
            |block: &mut Block, model| desugar::convert_local_function_to_assignment(block, model)
        );
        check_structural_pass!("rename_variables", code, |block: &mut Block, model| {
            variables::rename_variables(block, model)
        });
        check_structural_pass!("inject_global_values", code, |block: &mut Block, model| {
            inject::inject_global_values(block, model, &HashMap::new())
        });
    }
}

#[test]
fn require_passes_produce_valid_output_without_requires() {
    use r4::modules::MemoryModuleProvider;
    use r4::nodes::{Expression, StringExpression};
    use r4::rules::require::{apply_path_aliases, bundle_modules, RequirePathConverter};

    struct Echo;

    impl RequirePathConverter for Echo {
        fn convert(&self, path: &str) -> Option<Expression> {
            Some(Expression::String(StringExpression::from_value(path)))
        }
    }

    for code in PROGRAMS {
        check_structural_pass!("convert_require", code, |block: &mut Block, model| {
            r4::rules::require::convert_require(block, model, &Echo)
        });
        check_structural_pass!("apply_path_aliases", code, |block: &mut Block, model| {
            apply_path_aliases(block, model, [("@pkg", "src/pkg")])
        });
        check_structural_pass!("bundle_modules", code, |block: &mut Block, model| {
            bundle_modules(block, model, &MemoryModuleProvider::new())
        });
    }
}

#[test]
fn require_passes_handle_non_trivial_dependency_graphs() {
    use r4::modules::MemoryModuleProvider;
    use r4::rules::require::bundle_modules;

    let block = parse_with_dialect("local a = require('./a')\nreturn a.value", Dialect::Default);
    let model = analyze_with_dialect(&block, Dialect::Default);
    let mut block = block;
    let mut provider = MemoryModuleProvider::new();
    provider.insert(
        "a",
        "local b = require('./b')\nreturn { value = b.value + 1 }",
    );
    provider.insert("b", "return { value = 1 }");

    let bundled = bundle_modules(&mut block, &model, &provider)
        .expect("a non-trivial dependency graph must bundle");
    assert_eq!(bundled, 2);

    let output = render(&block);
    assert!(!output.contains("require("), "unexpected: {output}");
    assert!(
        output.contains("['a']") && output.contains("['b']"),
        "unexpected: {output}"
    );
    assert_output_valid_with_dialect(
        "bundle_modules",
        "dependency graph",
        &block,
        Dialect::Default,
    );
}

/// A rename must preserve the shape of the symbol graph: the same symbols with
/// the same kinds, implicitness and access counts. Only names may change, so a
/// bug that renames a syntactically fixed symbol (a colon receiver has no
/// declaration to rename) shows up as a changed shape or a spurious global.
fn symbol_shape(model: &SemanticModel) -> Vec<(&'static str, bool, usize, usize)> {
    let mut shape: Vec<_> = model
        .symbols
        .iter()
        .map(|symbol| {
            (
                symbol.kind.as_str(),
                symbol.is_implicit(),
                symbol.read_count,
                symbol.write_count,
            )
        })
        .collect();
    shape.sort_unstable();
    shape
}

/// Programs that only the rename oracle uses: colon methods, whose implicit
/// receiver must survive renaming.
const RENAME_PROGRAMS: &[&str] = &[
    "local t = {}\nfunction t:m(x) return self, x end\nreturn t",
    "local t = {}\nfunction t:m() local y = self return y end\nreturn t",
    // Reusing a short name must preserve the static binding graph even when
    // the shadowing declaration or its use is unreachable at runtime.
    "local a = 1\nif false then local b = 2\nprint(a) end\nreturn a",
    "local a = 1\nlocal b = 2\nif false then print(a) end\nreturn b",
    "local a = 1\nif false then local b = 2 end\nreturn a",
    "local first = 1\nif false then local second = 2\nlocal function f() return first end\nprint(f) end\nreturn first",
    "local long = 1\nif false then local function f() return a end\nprint(f) end\nreturn long",
];

#[test]
fn rename_preserves_the_symbol_graph() {
    for code in PROGRAMS.iter().chain(RENAME_PROGRAMS).copied() {
        let block = parse(code);
        let model = analyze(&block);
        let before = symbol_shape(&model);

        let mut renamed = block.clone();
        ensure_ok(
            variables::rename_variables(&mut renamed, &model),
            "rename_variables",
            code,
        );

        let output = render(&renamed);
        let after = symbol_shape(&analyze(&parse(&output)));

        assert_eq!(
            before, after,
            "renaming changed the symbol graph of `{code}`:\n{output}"
        );
    }
}
