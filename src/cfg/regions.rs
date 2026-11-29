//! Shared collection of the control-flow regions in an analyzed AST.
//!
//! The chunk is one region, and every function body is a separate region. Some
//! callers optimize only runtime code and must entirely ignore `type function`
//! subtrees, while validation also needs to inspect type-function bodies. The
//! collector in this module owns that traversal so no pass has to re-walk the
//! tree and rediscover each body's semantic scope.

use crate::nodes::{Block, BlockIdentity, Expression, Statement};
use crate::process::{ImmutableProcessor, ImmutableVisitor, Walk};
use crate::semantic::{ScopeId, SemanticModel};

use super::builder::{build_chunk, build_function, CfgError, CfgErrorKind};
use super::graph::ControlFlowGraph;

/// Selects which function bodies a region collection includes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum RegionSelection {
    /// The chunk and runtime function bodies; `type function` subtrees are
    /// skipped because they never execute at runtime.
    Runtime,
    /// The chunk and every function body, including `type function` bodies and
    /// functions nested inside them.
    AllFunctions,
}

/// One lowered control-flow region and the AST identity it came from.
#[derive(Debug)]
pub struct CfgRegion {
    /// The structural identity of the lowered block.
    pub identity: BlockIdentity,
    /// The semantic function scope that owns the block.
    pub scope: ScopeId,
    /// The lowered graph for the block.
    pub graph: ControlFlowGraph,
}

/// Collects the chunk and the selected function regions in tree order.
///
/// The chunk is always the first region. Every function body is matched to its
/// semantic function scope; a body without an identity or without a function
/// scope is reported as [`CfgErrorKind::MissingBlockIdentity`] instead of being
/// silently skipped.
pub fn build_cfg_regions(
    block: &Block,
    model: &SemanticModel,
    selection: RegionSelection,
) -> Result<Vec<CfgRegion>, CfgError> {
    let identity = block_identity(block)?;
    let scope = model.chunk_scope();
    let graph = build_chunk(block, model)?;
    let mut regions = vec![CfgRegion {
        identity,
        scope,
        graph,
    }];

    struct Collector<'a> {
        model: &'a SemanticModel,
        include_type_functions: bool,
        regions: Vec<CfgRegion>,
        error: Option<CfgError>,
    }

    impl Collector<'_> {
        fn check(&mut self, body: &Block) {
            if self.error.is_some() {
                return;
            }
            let identity = match block_identity(body) {
                Ok(identity) => identity,
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
            };
            let scope = match self.model.try_scope_of(body) {
                Ok(scope) if self.model.scope(scope).kind.is_function_boundary() => scope,
                Ok(_) | Err(_) => {
                    self.error = Some(missing_identity());
                    return;
                }
            };
            match build_function(body, self.model, scope) {
                Ok(graph) => self.regions.push(CfgRegion {
                    identity,
                    scope,
                    graph,
                }),
                Err(error) => self.error = Some(error),
            }
        }
    }

    impl ImmutableProcessor for Collector<'_> {
        fn process_statement(&mut self, statement: &Statement) {
            match statement {
                Statement::Function(function) => self.check(function.get_block()),
                Statement::LocalFunction(function) => self.check(function.get_block()),
                Statement::TypeFunction(function) if self.include_type_functions => {
                    self.check(function.get_block());
                }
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

    // The ordinary visitor descends into `type function` bodies and treats
    // type-level function expressions as runtime functions. Skip that subtree
    // entirely while preserving the normal recursive walk everywhere else.
    struct RuntimeWalk;

    impl ImmutableVisitor for RuntimeWalk {
        fn visit_statement(statement: &Statement, processor: &mut impl ImmutableProcessor) {
            processor.process_statement(statement);
            if !matches!(statement, Statement::TypeFunction(_)) {
                Self::visit_children(statement, processor);
            }
        }
    }

    let include_type_functions = selection == RegionSelection::AllFunctions;
    let mut collector = Collector {
        model,
        include_type_functions,
        regions: Vec::new(),
        error: None,
    };
    match selection {
        RegionSelection::Runtime => RuntimeWalk::visit_block(block, &mut collector),
        RegionSelection::AllFunctions => Walk::visit_block(block, &mut collector),
    }

    if let Some(error) = collector.error {
        return Err(error);
    }

    regions.append(&mut collector.regions);
    Ok(regions)
}

/// Builds the chunk and every runtime function body.
///
/// This is the runtime-only convenience form of [`build_cfg_regions`].
pub(crate) fn build_runtime_cfgs(
    block: &Block,
    model: &SemanticModel,
) -> Result<Vec<ControlFlowGraph>, CfgError> {
    Ok(
        build_cfg_regions(block, model, RegionSelection::Runtime)?
            .into_iter()
            .map(|region| {
                debug_assert_eq!(region.graph.function_scope, region.scope);
                region.graph
            })
            .collect(),
    )
}

fn block_identity(block: &Block) -> Result<BlockIdentity, CfgError> {
    block.get_identity().ok_or_else(missing_identity)
}

fn missing_identity() -> CfgError {
    CfgError {
        kind: CfgErrorKind::MissingBlockIdentity,
        line: None,
    }
}

#[cfg(test)]
mod test {
    use std::collections::HashSet;

    use super::*;
    use crate::Parser;

    fn analyze_luau(code: &str) -> (Block, SemanticModel) {
        let block = Parser::default()
            .luau()
            .parse(code)
            .unwrap_or_else(|error| panic!("failed to parse `{code}`: {error}"));
        let model = crate::semantic::SemanticAnalyzer::new()
            .analyze(&block)
            .unwrap_or_else(|error| panic!("failed to analyze `{code}`: {error}"));
        (block, model)
    }

    const MIXED_FUNCTIONS: &str = "local function runtime()\n    return 1\nend\nlocal expression = function()\n    return 2\nend\ntype function typed()\n    local nested = function()\n        return 3\n    end\nend\nreturn runtime, expression";

    fn local_function_body(block: &Block) -> &Block {
        let Statement::LocalFunction(function) = block
            .first_statement()
            .expect("the local function declaration")
        else {
            panic!("expected a local function declaration");
        };
        function.get_block()
    }

    #[test]
    fn runtime_collection_skips_type_function_subtrees() {
        let (block, model) = analyze_luau(MIXED_FUNCTIONS);

        let runtime = build_cfg_regions(&block, &model, RegionSelection::Runtime)
            .expect("runtime regions");
        let all = build_cfg_regions(&block, &model, RegionSelection::AllFunctions)
            .expect("all regions");

        assert_eq!(runtime.len(), 3, "chunk, runtime and function expression");
        assert_eq!(
            all.len(),
            5,
            "the type function and its nested expression are included too"
        );
        assert_eq!(runtime[0].scope, model.chunk_scope());
        assert_eq!(all[0].scope, model.chunk_scope());

        let runtime_scopes: HashSet<_> = runtime.iter().map(|region| region.scope).collect();
        let all_scopes: HashSet<_> = all.iter().map(|region| region.scope).collect();
        assert_eq!(runtime_scopes.len(), runtime.len());
        assert_eq!(all_scopes.len(), all.len());
        assert_eq!(
            all_scopes.difference(&runtime_scopes).count(),
            2,
            "the type function and the function expression in its body"
        );
    }

    #[test]
    fn regions_expose_their_identity_and_scope() {
        let (block, model) = analyze_luau(MIXED_FUNCTIONS);
        let regions = build_cfg_regions(&block, &model, RegionSelection::AllFunctions)
            .expect("all regions");

        let mut identities = HashSet::new();
        for region in &regions {
            assert!(identities.insert(region.identity));
            assert_eq!(region.graph.function_scope, region.scope);
        }
    }

    #[test]
    fn all_function_collection_reports_a_missing_type_function_identity() {
        let (block, model) = analyze_luau(
            "type function typed()\n    local nested = function()\n        return 3\n    end\nend\nreturn 0",
        );
        let Statement::TypeFunction(function) = block
            .first_statement()
            .expect("the type function declaration")
        else {
            panic!("expected a type function declaration");
        };
        function.get_block().clear_identity();

        let runtime = build_cfg_regions(&block, &model, RegionSelection::Runtime)
            .expect("runtime collection skips the type function");
        assert_eq!(runtime.len(), 1, "only the chunk is a runtime region");

        let error = build_cfg_regions(&block, &model, RegionSelection::AllFunctions)
            .expect_err("the all-function walk must inspect the type function body");
        assert_eq!(error.kind, CfgErrorKind::MissingBlockIdentity);
    }

    #[test]
    fn runtime_collection_reports_a_missing_runtime_function_identity() {
        let (block, model) = analyze_luau("local function runtime()\n    return 1\nend\nreturn runtime");
        local_function_body(&block).clear_identity();

        let error = build_cfg_regions(&block, &model, RegionSelection::Runtime)
            .expect_err("a missing runtime function identity must fail");
        assert_eq!(error.kind, CfgErrorKind::MissingBlockIdentity);
    }

    #[test]
    fn a_foreign_model_is_reported_as_a_missing_identity() {
        let (block, _) = analyze_luau("local function runtime()\n    return 1\nend\nreturn runtime");
        let (_, other_model) = analyze_luau("return 1");

        let error = build_cfg_regions(&block, &other_model, RegionSelection::Runtime)
            .expect_err("a foreign model must fail");
        assert_eq!(error.kind, CfgErrorKind::MissingBlockIdentity);
    }
}
