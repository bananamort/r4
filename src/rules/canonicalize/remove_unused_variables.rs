use std::collections::HashSet;
use std::fmt;

use crate::cfg::analysis::{Liveness, LivenessError, Reachability};
use crate::cfg::CfgError;
use crate::nodes::{Block, Expression, FunctionAssignment, Identifier, Statement};
use crate::process::{DefaultVisitor, Evaluator, NodeProcessor, NodeVisitor};
use crate::rules::canonicalize::cfg_utils::build_runtime_cfgs;
use crate::semantic::{SemanticModel, SymbolId};
use crate::utils::expressions_as_statement;

/// An error produced while removing unused variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnusedVariableError {
    /// A declaration is not bound in the semantic model. This usually means
    /// the AST does not match the analyzed model.
    UnresolvedDeclaration {
        /// The name of the unresolved declaration.
        name: String,
        /// The source line of the declaration, if known.
        line: Option<usize>,
    },
    /// A runtime control-flow graph could not be built.
    Cfg(CfgError),
    /// Reachability or liveness could not be computed.
    Liveness(LivenessError),
}

impl From<CfgError> for UnusedVariableError {
    fn from(error: CfgError) -> Self {
        Self::Cfg(error)
    }
}

impl From<LivenessError> for UnusedVariableError {
    fn from(error: LivenessError) -> Self {
        Self::Liveness(error)
    }
}

impl fmt::Display for UnusedVariableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnusedVariableError::UnresolvedDeclaration { name, line } => match line {
                Some(line) => write!(
                    f,
                    "line {}: declaration of `{}` is not bound in the semantic model",
                    line, name
                ),
                None => write!(
                    f,
                    "declaration of `{}` is not bound in the semantic model",
                    name
                ),
            },
            UnusedVariableError::Cfg(error) => write!(f, "{}", error),
            UnusedVariableError::Liveness(error) => write!(f, "{}", error),
        }
    }
}

impl std::error::Error for UnusedVariableError {}

/// Removes local variables and local functions that are never read.
///
/// Unused detection combines the syntactic `Symbol::read_count` with CFG
/// reachability: a read that appears only after an unconditional `return`,
/// `break`, `continue`, or a `goto` that jumps past it does not keep the
/// declaration alive. The initializer values are preserved as expression
/// statements when they are observable, so an initializer that raises a runtime
/// error still runs (see [`crate::semantic::has_observable_effect`]).
///
/// Only single-variable assignments and assignments whose variables are all
/// unused are rewritten: partially-used multi-assignments are left untouched
/// because removing them requires re-aligning multiple return values.
///
/// Declarations are resolved through the structural bindings recorded by
/// semantic analysis, so the pass works on token-less trees. When any
/// declaration cannot be resolved the pass fails without modifying the block.
pub fn remove_unused_variables(
    block: &mut Block,
    model: &SemanticModel,
) -> Result<usize, UnusedVariableError> {
    validate_declarations(block, model)?;

    let mut reachable_reads = HashSet::new();
    for cfg in build_runtime_cfgs(block, model)? {
        let liveness = Liveness::analyze(&cfg, model)?;
        let reachability = Reachability::analyze(&cfg);
        for block_id in reachability.reachable_blocks() {
            let index = block_id.index();
            for uses in &liveness.statement_uses[index] {
                reachable_reads.extend(uses.iter_ones().map(|bit| SymbolId(bit as u32)));
            }
            reachable_reads.extend(
                liveness.terminator_uses[index]
                    .iter_ones()
                    .map(|bit| SymbolId(bit as u32)),
            );
        }
    }

    let mut processor = Processor {
        model,
        evaluator: Evaluator::default(),
        reachable_reads: &reachable_reads,
        removed: 0,
    };
    DefaultVisitor::visit_block(block, &mut processor);

    Ok(processor.removed)
}

fn validate_declarations(
    block: &mut Block,
    model: &SemanticModel,
) -> Result<(), UnusedVariableError> {
    let mut validator = Validator { model, error: None };
    DefaultVisitor::visit_block(block, &mut validator);

    match validator.error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

struct Validator<'a> {
    model: &'a SemanticModel,
    error: Option<UnusedVariableError>,
}

impl Validator<'_> {
    fn check(&mut self, identifier: &Identifier) {
        if self.error.is_some() {
            return;
        }
        if let Err(error) = resolve_declaration(self.model, identifier) {
            self.error = Some(error);
        }
    }
}

impl NodeProcessor for Validator<'_> {
    fn process_local_assign_statement(
        &mut self,
        assignment: &mut crate::nodes::VariableAssignment,
    ) {
        for variable in assignment.iter_variables() {
            self.check(variable.get_identifier());
        }
    }

    fn process_local_function_statement(&mut self, function: &mut FunctionAssignment) {
        self.check(function.get_identifier());
    }
}

fn resolve_declaration(
    model: &SemanticModel,
    identifier: &Identifier,
) -> Result<SymbolId, UnusedVariableError> {
    model
        .resolve_identifier(identifier)
        .ok_or_else(|| UnusedVariableError::UnresolvedDeclaration {
            name: identifier.get_name().clone(),
            line: identifier
                .get_token()
                .and_then(|token| token.get_line_number()),
        })
}

struct Processor<'a> {
    model: &'a SemanticModel,
    evaluator: Evaluator,
    reachable_reads: &'a HashSet<SymbolId>,
    removed: usize,
}

impl Processor<'_> {
    /// Returns the symbol of a removable declaration, or `None` when the
    /// declaration is read in reachable code, written again later, or could not
    /// be resolved.
    ///
    /// A declaration may only be removed when it is the symbol's *only* write:
    /// if a later `x = ...` exists, removing `local x` would turn that write
    /// into an assignment to a global.
    fn removable_symbol(&self, identifier: &Identifier) -> Option<SymbolId> {
        let symbol = resolve_declaration(self.model, identifier)
            .expect("declarations were validated before the rewrite");
        // A lexical `_ENV` is the implicit base of every global access in its
        // scope. Its read count cannot see those accesses, so it is never
        // removable even when it looks unused.
        if self.model.symbol(symbol).name == "_ENV" {
            return None;
        }
        let info = self.model.symbol(symbol);
        if !self.model.is_immutable(symbol) {
            return None;
        }
        // A syntactically unread local is removable. When there are syntactic
        // reads, at least one must be reachable from the chunk or a runtime
        // function entry: reads in dead CFG blocks are unobservable.
        if info.read_count > 0 && self.reachable_reads.contains(&symbol) {
            return None;
        }
        Some(symbol)
    }

    fn side_effects<'a>(&self, values: impl Iterator<Item = &'a Expression>) -> Vec<Expression> {
        values
            .filter(|value| {
                crate::semantic::has_observable_effect(self.model, &self.evaluator, value)
            })
            .cloned()
            .collect()
    }
}

impl NodeProcessor for Processor<'_> {
    fn process_block(&mut self, block: &mut Block) {
        let mut statements = block.take_statements();

        statements.retain_mut(|statement| self.keep_statement(statement));

        block.set_statements(statements);
    }
}

impl Processor<'_> {
    fn keep_statement(&mut self, statement: &mut Statement) -> bool {
        match statement {
            Statement::LocalAssign(assignment) => {
                // Removing variables from a multi-assignment changes value
                // alignment; only single-variable assignments are rewritten.
                if assignment.variables_len() != 1 {
                    return true;
                }

                let is_unused = {
                    let identifier = assignment
                        .iter_variables()
                        .next()
                        .expect("a local assignment has at least one identifier");
                    // A `<close>` local closes its value when the scope exits;
                    // removing the declaration would drop that call. A `<const>`
                    // local is left alone for symmetry — the pass never needs to
                    // rewrite an attributed declaration.
                    identifier.get_attribute().is_none()
                        && self.removable_symbol(identifier.get_identifier()).is_some()
                };

                if !is_unused {
                    return true;
                }

                let values = self.side_effects(assignment.iter_values());
                if values.is_empty() {
                    self.removed += 1;
                    false
                } else {
                    *statement = expressions_as_statement(values);
                    self.removed += 1;
                    true
                }
            }
            Statement::LocalFunction(function)
                if self.removable_symbol(function.get_identifier()).is_some() =>
            {
                self.removed += 1;
                false
            }
            _ => true,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::{
        analyze_lua52_with_tokens, analyze_with_tokens, generate, parse,
    };
    use crate::semantic::SemanticAnalyzer;

    #[test]
    fn removes_unused_local_assignments() {
        let (mut block, model) = analyze_with_tokens("local unused = 1\nreturn 2");

        let removed = remove_unused_variables(&mut block, &model)
            .expect("unused variable removal must succeed with tokens");

        assert_eq!(removed, 1);
        assert_eq!(generate(&block).trim(), "return 2");
    }

    #[test]
    fn keeps_unused_lexical_environments() {
        let (mut block, model) = analyze_with_tokens("local _ENV = {}\nreturn 1");

        let removed = remove_unused_variables(&mut block, &model)
            .expect("unused variable removal must succeed with tokens");

        assert_eq!(removed, 0);
        assert!(generate(&block).contains("_ENV"));
    }

    #[test]
    fn preserves_side_effects_of_unused_initializers() {
        let (mut block, model) = analyze_with_tokens("local unused = compute()\nreturn 2");

        let removed = remove_unused_variables(&mut block, &model)
            .expect("unused variable removal must succeed with tokens");

        assert_eq!(removed, 1);
        assert_eq!(generate(&block).trim(), "compute()\n\nreturn 2");
    }

    #[test]
    fn keeps_used_locals() {
        let (mut block, model) = analyze_with_tokens("local used = 1\nreturn used");

        let removed = remove_unused_variables(&mut block, &model)
            .expect("unused variable removal must succeed with tokens");

        assert_eq!(removed, 0);
        assert_eq!(generate(&block).trim(), "local used = 1\n\nreturn used");
    }

    #[test]
    fn removes_unused_local_functions() {
        let (mut block, model) =
            analyze_with_tokens("local function unused() return 1 end\nreturn 2");

        let removed = remove_unused_variables(&mut block, &model)
            .expect("unused variable removal must succeed with tokens");

        assert_eq!(removed, 1);
        assert_eq!(generate(&block).trim(), "return 2");
    }

    #[test]
    fn keeps_partially_used_multi_assignments() {
        let (mut block, model) = analyze_with_tokens("local a, b = 1, 2\nreturn b");

        let removed = remove_unused_variables(&mut block, &model)
            .expect("unused variable removal must succeed with tokens");

        assert_eq!(removed, 0);
    }

    #[test]
    fn works_without_token_data() {
        let mut block = parse("local unused = 1\nreturn 2");
        let model = SemanticAnalyzer::new()
            .analyze(&block)
            .expect("semantic analysis must succeed");

        let removed = remove_unused_variables(&mut block, &model)
            .expect("token-less declarations must be removable");

        assert_eq!(removed, 1);
        let output = generate(&block);
        assert!(!output.contains("unused"), "unexpected: {output}");
    }

    #[test]
    fn preserves_erroring_initializers_of_unused_locals() {
        // `a + 1` raises when `a` is not a number; removing the unused local must
        // still evaluate its initializer.
        let (mut block, model) = analyze_with_tokens("local unused = a + 1\nreturn 2");

        let removed = remove_unused_variables(&mut block, &model)
            .expect("unused variable removal must succeed with tokens");

        assert_eq!(removed, 1);
        let output = generate(&block);
        assert!(!output.contains("unused"), "unexpected: {output}");
        assert!(
            output.contains("a + 1"),
            "the initializer must survive: {output}"
        );
    }

    #[test]
    fn removes_locals_read_only_after_return_or_break() {
        let cases = [
            "local unused = 1\ndo return 2 end\nprint(unused)",
            "local unused = 1\nwhile true do\n    do break end\n    print(unused)\nend\nreturn 2",
            "local unused = 1\nwhile true do\n    do continue end\n    print(unused)\nend\nreturn 2",
            "local function f()\n    local unused = 1\n    do return 2 end\n    print(unused)\nend\nreturn f",
        ];

        for code in cases {
            let (mut block, model) = analyze_with_tokens(code);
            remove_unused_variables(&mut block, &model)
                .unwrap_or_else(|error| panic!("`{code}`: {error}"));
            let output = generate(&block);
            assert!(!output.contains("local unused"), "`{code}`: {output}");
            parse(&output);
        }
    }

    #[test]
    fn removes_locals_read_only_after_goto() {
        let (mut block, model) = analyze_lua52_with_tokens(
            "local unused = 1\ngoto done\nprint(unused)\n::done::\nreturn 2",
        );

        remove_unused_variables(&mut block, &model).expect("unused removal");

        let output = generate(&block);
        assert!(!output.contains("local unused"), "{output}");
        parse(&output);
    }

    #[test]
    fn ignores_captured_reads_in_unreachable_closure_blocks() {
        let (mut block, model) = analyze_with_tokens(
            "local captured = 1\nlocal function f()\n    do return 2 end\n    print(captured)\nend\nreturn f",
        );

        remove_unused_variables(&mut block, &model).expect("unused removal");

        let output = generate(&block);
        assert!(!output.contains("local captured"), "{output}");
        parse(&output);
    }

    #[test]
    fn keeps_captured_reads_in_reachable_closure_blocks() {
        let (mut block, model) = analyze_with_tokens(
            "local captured = 1\nlocal function f()\n    return captured\nend\nreturn f",
        );

        remove_unused_variables(&mut block, &model).expect("unused removal");

        let output = generate(&block);
        assert!(output.contains("local captured"), "{output}");
        parse(&output);
    }

    #[test]
    fn keeps_reachable_type_field_namespaces() {
        let (mut block, model) =
            analyze_with_tokens("local M = {}\nlocal value: M.Player = nil\nreturn value");

        remove_unused_variables(&mut block, &model).expect("unused removal");

        let output = generate(&block);
        assert!(output.contains("local M"), "{output}");
        assert!(output.contains("M.Player"), "{output}");
        parse(&output);
    }

    #[test]
    fn removes_unused_locals_with_total_initializers() {
        // A variable read cannot raise, so the unused local is removable.
        let (mut block, model) = analyze_with_tokens("local a = 1\nlocal unused = a\nreturn 2");

        let removed = remove_unused_variables(&mut block, &model)
            .expect("unused variable removal must succeed with tokens");

        assert!(removed >= 1);
        assert!(!generate(&block).contains("unused"));
    }
}
