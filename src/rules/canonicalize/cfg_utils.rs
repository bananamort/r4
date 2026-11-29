//! Shared control-flow graph construction for canonicalization passes.
//!
//! Most canonicalization passes optimize one runtime function at a time: the
//! chunk is one region, and every `function` statement/expression body is a
//! separate region. Type functions run at type-check time and are deliberately
//! excluded from this runtime view.

use crate::cfg::{
    build_chunk, build_function, CfgError, CfgErrorKind, ControlFlowGraph,
};
use crate::nodes::{Block, Expression, Statement};
use crate::process::{ImmutableProcessor, ImmutableVisitor, Walk};
use crate::semantic::SemanticModel;

/// Builds the CFG of the chunk and every runtime nested function body.
///
/// The function bodies are collected through the read-only tree walk, skipping
/// `type function` bodies because they never execute at runtime. Every body is
/// matched to its semantic function scope; a missing or non-function scope is
/// reported as [`CfgErrorKind::MissingBlockIdentity`] instead of silently
/// omitting the body.
pub(crate) fn build_runtime_cfgs(
    block: &Block,
    model: &SemanticModel,
) -> Result<Vec<ControlFlowGraph>, CfgError> {
    let mut graphs = vec![build_chunk(block, model)?];

    struct Collector<'a> {
        model: &'a SemanticModel,
        graphs: Vec<ControlFlowGraph>,
        error: Option<CfgError>,
    }

    impl Collector<'_> {
        fn check(&mut self, body: &Block) {
            if self.error.is_some() {
                return;
            }
            let scope = match self.model.try_scope_of(body) {
                Ok(scope) if self.model.scope(scope).kind.is_function_boundary() => scope,
                Ok(_) | Err(_) => {
                    self.error = Some(CfgError {
                        kind: CfgErrorKind::MissingBlockIdentity,
                        line: None,
                    });
                    return;
                }
            };
            match build_function(body, self.model, scope) {
                Ok(graph) => self.graphs.push(graph),
                Err(error) => self.error = Some(error),
            }
        }
    }

    impl ImmutableProcessor for Collector<'_> {
        fn process_statement(&mut self, statement: &Statement) {
            match statement {
                Statement::Function(function) => self.check(function.get_block()),
                Statement::LocalFunction(function) => self.check(function.get_block()),
                Statement::TypeFunction(_) => {}
                _ => {}
            }
        }

        fn process_expression(&mut self, expression: &Expression) {
            if let Expression::Function(function) = expression {
                self.check(function.get_block());
            }
        }
    }

    // The ordinary visitor would descend into a `type function` body and treat
    // type-level function expressions as runtime functions. Skip that subtree
    // entirely while preserving the normal recursive walk everywhere else.
    struct RuntimeWalk;

    impl ImmutableVisitor for RuntimeWalk {
        fn visit_statement(
            statement: &Statement,
            processor: &mut impl ImmutableProcessor,
        ) {
            processor.process_statement(statement);
            if !matches!(statement, Statement::TypeFunction(_)) {
                Self::visit_children(statement, processor);
            }
        }
    }

    let mut collector = Collector {
        model,
        graphs: Vec::new(),
        error: None,
    };
    RuntimeWalk::visit_block(block, &mut collector);

    if let Some(error) = collector.error {
        return Err(error);
    }

    graphs.append(&mut collector.graphs);
    Ok(graphs)
}
