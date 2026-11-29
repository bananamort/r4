use std::collections::HashSet;
use std::fmt;

use bitvec::prelude::*;

use crate::cfg::analysis::{Liveness, LivenessError};
use crate::cfg::{CfgError, StatementOrigin};
use crate::nodes::{Block, Statement, Variable};
use crate::process::{DefaultVisitor, Evaluator, NodeProcessor, NodeVisitor};
use crate::rules::canonicalize::cfg_utils::build_runtime_cfgs;
use crate::semantic::{SemanticModel, SymbolKind};

/// An error produced while removing dead stores.
#[derive(Clone, Debug, PartialEq)]
pub enum DeadStoreError {
    /// The control flow graph could not be built.
    Cfg(CfgError),
    /// Liveness could not be computed.
    Liveness(LivenessError),
}

impl From<CfgError> for DeadStoreError {
    fn from(error: CfgError) -> Self {
        DeadStoreError::Cfg(error)
    }
}

impl From<LivenessError> for DeadStoreError {
    fn from(error: LivenessError) -> Self {
        DeadStoreError::Liveness(error)
    }
}

impl fmt::Display for DeadStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeadStoreError::Cfg(error) => write!(f, "{}", error),
            DeadStoreError::Liveness(error) => write!(f, "{}", error),
        }
    }
}

impl std::error::Error for DeadStoreError {}

/// Removes assignments whose value can never be observed.
///
/// An assignment is dead when the written local is not live after the write and
/// evaluating the assigned values is unobservable: they have no side effects and
/// cannot raise a runtime error, so deleting them cannot change behavior (see
/// [`crate::semantic::has_observable_effect`]). Liveness is computed over the
/// control flow graph, so stores that are overwritten on every path, or written
/// before an unconditional return, are removed while stores in conditional
/// branches are kept.
///
/// Writes to captured locals are never removed: a nested function may observe
/// the value even when the enclosing function never reads it.
///
/// Statements are matched to the AST through structural origins recorded by
/// semantic analysis, so the pass works on token-less trees.
pub fn remove_dead_stores(
    block: &mut Block,
    model: &SemanticModel,
) -> Result<usize, DeadStoreError> {
    let graphs = build_runtime_cfgs(block, model)?;
    let evaluator = Evaluator::default();
    let mut dead_statements: HashSet<StatementOrigin> = HashSet::new();

    for cfg in &graphs {
        let liveness = Liveness::analyze(cfg, model)?;

        for block_id in cfg.iter_block_ids() {
            let index = block_id.index();
            let statements = &cfg.blocks[index].statements;

            let mut live = liveness.live_out[index].clone();
            for bit in liveness.terminator_uses[index].iter_ones() {
                live.set(bit, true);
            }

            for statement_index in (0..statements.len()).rev() {
                let defs = &liveness.statement_defs[index][statement_index];
                let uses = &liveness.statement_uses[index][statement_index];

                if is_dead_store(&statements[statement_index], defs, &live, model, &evaluator) {
                    let origin = cfg.blocks[index]
                        .statement_origin(statement_index)
                        .expect("the CFG records an origin for every emitted statement");
                    dead_statements.insert(origin);
                }

                // Transfer: the statement's definitions no longer matter, its
                // uses become live.
                for bit in defs.iter_ones() {
                    live.set(bit, false);
                }
                for bit in uses.iter_ones() {
                    live.set(bit, true);
                }
            }
        }
    }

    if dead_statements.is_empty() {
        return Ok(0);
    }

    let mut remover = DeadStoreRemover {
        dead_statements,
        removed: 0,
    };
    DefaultVisitor::visit_block(block, &mut remover);

    Ok(remover.removed)
}

fn is_dead_store(
    statement: &Statement,
    defs: &BitVec,
    live: &BitVec,
    model: &SemanticModel,
    evaluator: &Evaluator,
) -> bool {
    let (symbol, values_are_unobservable) = match statement {
        Statement::Assign(assignment) => {
            if assignment.variables_len() != 1 {
                return false;
            }

            let Some(Variable::Identifier(identifier)) = assignment.iter_variables().next() else {
                return false;
            };

            // Liveness resolved every identifier in the graph before this check runs.
            let symbol = model
                .resolve_identifier(identifier)
                .expect("liveness resolved every identifier in the graph");
            (
                symbol,
                assignment
                    .iter_values()
                    .all(|value| !crate::semantic::has_observable_effect(model, evaluator, value)),
            )
        }
        Statement::Function(function) => {
            let name = function.get_name();
            if !name.get_field_names().is_empty() || name.get_method().is_some() {
                return false;
            }

            let symbol = model
                .resolve_identifier(name.get_name())
                .expect("liveness resolved every identifier in the graph");
            // Creating the closure does not execute its body.
            (symbol, true)
        }
        _ => return false,
    };

    let symbol_info = model.symbol(symbol);
    if symbol_info.kind != SymbolKind::Local || !symbol_info.capturing_scopes.is_empty() {
        return false;
    }
    // Global accesses implicitly read a lexical `_ENV` even when the model's
    // direct read count is zero; never remove a store that can change which
    // table those accesses resolve through.
    if symbol_info.name == "_ENV" {
        return false;
    }

    // Exactly this symbol must be defined, and it must not be live after.
    if defs.count_ones() != 1 || !defs[symbol.index()] {
        return false;
    }
    if live[symbol.index()] {
        return false;
    }

    values_are_unobservable
}

struct DeadStoreRemover {
    dead_statements: HashSet<StatementOrigin>,
    removed: usize,
}

impl NodeProcessor for DeadStoreRemover {
    fn process_block(&mut self, block: &mut Block) {
        let identity = block
            .get_identity()
            .expect("block identities were validated before the rewrite");
        let mut statements = block.take_statements();
        let mut index = 0;
        statements.retain(|_| {
            let origin = StatementOrigin {
                block: identity,
                index,
            };
            index += 1;
            if self.dead_statements.contains(&origin) {
                self.removed += 1;
                false
            } else {
                true
            }
        });
        block.set_statements(statements);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::{analyze_with_tokens, generate, parse};
    use crate::semantic::SemanticAnalyzer;

    #[test]
    fn removes_overwritten_stores() {
        let (mut block, model) = analyze_with_tokens("local x\nx = 1\nx = 2\nreturn x");

        let removed = remove_dead_stores(&mut block, &model)
            .expect("dead store removal must succeed with tokens");

        assert_eq!(removed, 1);
        let output = generate(&block);
        assert!(!output.contains("x = 1"), "unexpected: {output}");
        assert!(output.contains("x = 2"), "unexpected: {output}");
        parse(&output);
    }

    #[test]
    fn keeps_conditional_stores() {
        let (mut block, model) = analyze_with_tokens(
            r#"
            local x
            if condition then
                x = 1
            else
                x = 2
            end
            return x
            "#,
        );

        let removed = remove_dead_stores(&mut block, &model)
            .expect("dead store removal must succeed with tokens");
        assert_eq!(removed, 0, "both stores reach the return");
    }

    #[test]
    fn keeps_stores_to_a_lexical_environment() {
        let (mut block, model) = analyze_with_tokens("local _ENV = {}\n_ENV = {}\nprint('x')");

        let removed = remove_dead_stores(&mut block, &model)
            .expect("dead store removal must succeed with tokens");

        assert_eq!(removed, 0);
        assert!(generate(&block).contains("_ENV ="));
    }

    #[test]
    fn keeps_stores_to_captured_locals() {
        let (mut block, model) = analyze_with_tokens(
            r#"
            local x
            local function observe()
                return x
            end
            x = 1
            return observe
            "#,
        );

        let removed = remove_dead_stores(&mut block, &model)
            .expect("dead store removal must succeed with tokens");
        assert_eq!(removed, 0, "a nested function can observe the store");
    }

    #[test]
    fn keeps_side_effecting_stores() {
        let (mut block, model) = analyze_with_tokens("local x\nx = compute()\nx = 2\nreturn x");

        let removed = remove_dead_stores(&mut block, &model)
            .expect("dead store removal must succeed with tokens");
        assert_eq!(removed, 0, "the call must keep running");
    }

    #[test]
    fn works_without_token_data() {
        let mut block = parse("local x\nx = 1\nx = 2\nreturn x");
        let model = SemanticAnalyzer::new()
            .analyze(&block)
            .expect("semantic analysis must succeed");

        let removed =
            remove_dead_stores(&mut block, &model).expect("token-less stores must be removable");

        assert_eq!(removed, 1);
        let output = generate(&block);
        assert!(!output.contains("x = 1"), "unexpected: {output}");
    }

    #[test]
    fn keeps_stores_whose_value_can_raise() {
        // `a + 1` raises when `a` is not a number, so the overwritten store is
        // observable and must stay.
        let (mut block, model) =
            analyze_with_tokens("local x\nlocal a = 1\nx = a + 1\nx = 2\nreturn x");

        let removed = remove_dead_stores(&mut block, &model)
            .expect("dead store removal must succeed with tokens");

        assert_eq!(removed, 0, "the value can raise");
        assert!(generate(&block).contains("a + 1"));
    }

    #[test]
    fn removes_dead_bare_function_assignments() {
        let (mut block, model) =
            analyze_with_tokens("local Unused\ndo function Unused(a) return a end end\nreturn 0");

        let removed =
            remove_dead_stores(&mut block, &model).expect("dead function stores must be removable");

        assert_eq!(removed, 1);
        let output = generate(&block);
        assert!(!output.contains("function Unused"), "unexpected: {output}");
        parse(&output);
    }

    #[test]
    fn keeps_bare_function_assignments_that_are_read() {
        let (mut block, model) =
            analyze_with_tokens("local Used\nfunction Used() return 1 end\nreturn Used()");

        let removed =
            remove_dead_stores(&mut block, &model).expect("dead store removal must succeed");

        assert_eq!(removed, 0);
        assert!(generate(&block).contains("function Used"));
    }

    #[test]
    fn keeps_bare_functions_captured_by_another_closure() {
        let (mut block, model) = analyze_with_tokens(
            "local value\nlocal function observe() return value end\n\
             function value() return 1 end\nreturn observe",
        );

        let removed =
            remove_dead_stores(&mut block, &model).expect("dead store removal must succeed");

        assert_eq!(removed, 0, "the closure can observe the function value");
    }

    #[test]
    fn removes_dead_stores_inside_every_function_form() {
        let cases = [
            "local function f()\n    local x\n    x = 1\n    return 2\nend\nreturn f",
            "local f\nfunction f()\n    local x\n    x = 1\n    return 2\nend\nreturn f",
            "local f = function()\n    local x\n    x = 1\n    return 2\nend\nreturn f",
            "local function f()\n    local x\n    x = 1\n    do return 2 end\n    x = 2\nend\nreturn f",
            "local function f()\n    local x\n    x = 1\n    x = 2\n    while condition do\n        x = 3\n    end\n    return x\nend\nreturn f",
        ];

        for code in cases {
            let (mut block, model) = analyze_with_tokens(code);
            let removed = remove_dead_stores(&mut block, &model)
                .unwrap_or_else(|error| panic!("`{code}`: {error}"));
            assert!(removed >= 1, "`{code}`: {}", generate(&block));
            assert!(!generate(&block).contains("x = 1"), "`{code}`");
            parse(&generate(&block));
        }
    }

    #[test]
    fn removes_dead_stores_before_a_goto_inside_a_function() {
        let code = "local function f()\n    local x\n    x = 1\n    goto done\n    x = 2\n    ::done::\n    return 2\nend\nreturn f";
        let mut block = crate::Parser::default()
            .lua52()
            .parse(code)
            .expect("the Lua 5.2 function parses");
        let model = crate::semantic::SemanticAnalyzer::new()
            .with_dialect(crate::Dialect::Lua52)
            .analyze(&block)
            .expect("the Lua 5.2 function analyzes");

        let removed = remove_dead_stores(&mut block, &model).expect("dead store removal");

        assert!(removed >= 1);
        let output = generate(&block);
        assert!(!output.contains("x = 1"), "{output}");
    }

    #[test]
    fn never_removes_stores_to_locals_captured_inside_a_function() {
        let (mut block, model) = analyze_with_tokens(
            "local function outer()\n    local x\n    local function inner() return x end\n    x = 1\n    return inner\nend\nreturn outer",
        );

        assert_eq!(
            remove_dead_stores(&mut block, &model).expect("dead store removal"),
            0,
            "a nested closure can observe the store"
        );
    }

    #[test]
    fn never_removes_global_function_declarations() {
        let (mut block, model) = analyze_with_tokens("function global_name() end\nreturn 0");

        let removed =
            remove_dead_stores(&mut block, &model).expect("dead store removal must succeed");

        assert_eq!(removed, 0);
        assert!(generate(&block).contains("function global_name"));
    }
}
