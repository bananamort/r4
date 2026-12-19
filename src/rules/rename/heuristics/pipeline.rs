//! Top-down hybrid renaming driver combining deterministic heuristics with a
//! pluggable single-symbol resolver.
//!
//! Bindings are processed strictly in top-down declaration order:
//! 1. Deterministic heuristics run on the live AST + semantic model.
//! 2. Valid, non-conflicting heuristic renames apply immediately via
//!    [`rename_symbol_with_options`] so downstream rules see the clean upstream
//!    name.
//! 3. Unresolved, conflicting, or deferred weak bindings receive a budgeted
//!    [`UnresolvedSymbolContext`] and invoke the caller-supplied resolver
//!    callback; if the resolver returns a safe name, it applies immediately and
//!    downstream heuristics resume top-down.

use std::fmt;

use crate::nodes::Block;
use crate::parser::Dialect;
use crate::rules::rename::variables::{rename_symbol_with_options, RenameOptions};
use crate::semantic::{SemanticAnalyzer, SemanticError, SymbolId};

use super::context::{
    extract_symbol_context, SymbolContextOptions, UnresolvedSymbolContext, UsageIndex,
};
use super::{suggest_symbol_candidate, HeuristicError, HeuristicOptions};

/// Where a top-down rename decision came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameSource {
    /// Produced deterministically by `r4`'s heuristic rules.
    Heuristic,
    /// Returned by the caller-supplied fallback resolver.
    Resolver,
}

/// One applied rename recorded by [`rename_top_down_with_resolver`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameEvent {
    /// Renamed symbol.
    pub symbol: SymbolId,
    /// Spelling before the rename.
    pub previous_name: String,
    /// Spelling after the rename.
    pub new_name: String,
    /// Whether heuristics or the fallback resolver supplied `new_name`.
    pub source: RenameSource,
}

/// Configuration for [`rename_top_down_with_resolver`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HybridRenameOptions {
    /// Options for deterministic heuristic suggestions.
    pub heuristics: HeuristicOptions,
    /// Context-window budget passed to the fallback resolver.
    pub context: SymbolContextOptions,
    /// Conflict/reserved-name options passed to [`rename_symbol_with_options`].
    pub rename: RenameOptions,
    /// When `true`, weak bare-root aliases (`local v0 = script`, `workspace`,
    /// `game`) with no stronger multi-node clue defer to the resolver instead
    /// of settling for the bare root name.
    pub defer_weak_aliases: bool,
}

/// Summary of a top-down hybrid rename pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HybridRenameReport {
    /// Number of symbols renamed deterministically by heuristics.
    pub heuristic_renames: usize,
    /// Number of symbols renamed by the fallback resolver.
    pub resolver_renames: usize,
    /// Unresolved symbols left untouched because neither heuristics nor the
    /// resolver produced a conflict-free name.
    pub skipped_symbols: Vec<SymbolId>,
    /// Ordered trace of every applied rename.
    pub events: Vec<RenameEvent>,
}

/// Error returned by [`rename_top_down_with_resolver`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HybridRenameError {
    /// Semantic analysis of the block failed.
    Analysis(SemanticError),
    /// Heuristic or context inspection failed.
    Heuristic(HeuristicError),
}

impl HybridRenameError {
    /// Returns a stable machine-readable code for this error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Analysis(error) => error.code(),
            Self::Heuristic(error) => error.code(),
        }
    }
}

impl fmt::Display for HybridRenameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Analysis(error) => write!(f, "{error}"),
            Self::Heuristic(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for HybridRenameError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Analysis(error) => Some(error),
            Self::Heuristic(error) => Some(error),
        }
    }
}

impl From<SemanticError> for HybridRenameError {
    fn from(error: SemanticError) -> Self {
        Self::Analysis(error)
    }
}

impl From<HeuristicError> for HybridRenameError {
    fn from(error: HeuristicError) -> Self {
        Self::Heuristic(error)
    }
}

/// Walks bindings top-down in source order, applying deterministic heuristics
/// immediately and pausing to invoke `resolver` on unresolved, conflicting, or
/// deferred weak bindings so downstream heuristics see clean upstream names.
pub fn rename_top_down_with_resolver<F>(
    block: &mut Block,
    dialect: Dialect,
    options: &HybridRenameOptions,
    mut resolver: F,
) -> Result<HybridRenameReport, HybridRenameError>
where
    F: FnMut(&UnresolvedSymbolContext) -> Option<String>,
{
    let analyzer = SemanticAnalyzer::new().with_dialect(dialect);
    let mut model = analyzer.analyze(block)?;
    let declaration_order: Vec<SymbolId> = UsageIndex::build(block, &model)
        .declaration_order()
        .to_vec();

    let mut report = HybridRenameReport::default();

    for symbol in declaration_order {
        let Some(info) = model.try_symbol(symbol) else {
            continue;
        };
        let current_name = info.name.clone();

        if let Some((suggested, is_weak)) =
            suggest_symbol_candidate(block, &model, symbol, &options.heuristics)?
        {
            if !(options.defer_weak_aliases && is_weak) {
                if suggested == current_name {
                    continue;
                }
                if rename_symbol_with_options(block, &model, symbol, &suggested, &options.rename)
                    .is_ok()
                {
                    report.heuristic_renames += 1;
                    report.events.push(RenameEvent {
                        symbol,
                        previous_name: current_name,
                        new_name: suggested,
                        source: RenameSource::Heuristic,
                    });
                    model = analyzer.analyze(block)?;
                    continue;
                }
            }
        }

        let context = extract_symbol_context(block, &model, symbol, &options.context)?;
        if let Some(candidate) = resolver(&context) {
            if !candidate.is_empty() && candidate != current_name {
                if rename_symbol_with_options(block, &model, symbol, &candidate, &options.rename)
                    .is_ok()
                {
                    report.resolver_renames += 1;
                    report.events.push(RenameEvent {
                        symbol,
                        previous_name: current_name,
                        new_name: candidate,
                        source: RenameSource::Resolver,
                    });
                    model = analyzer.analyze(block)?;
                    continue;
                }
            }
        }

        report.skipped_symbols.push(symbol);
    }

    Ok(report)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::generator::{LuaGenerator, ReadableLuaGenerator};
    use crate::Parser;

    #[test]
    fn top_down_resolver_unlocks_downstream_heuristics() {
        let code = r#"
            local v0 = script.Parent.Parent
            local v1 = v0.Configuration
            local v2 = v0:FindFirstChildWhichIsA("Frame")
            local v3 = v2:WaitForChild("Title")
            return v1, v2, v3
        "#;
        let mut block = Parser::default()
            .luau()
            .parse(code)
            .expect("valid Luau test script");

        let mut queries = Vec::new();
        let report = rename_top_down_with_resolver(
            &mut block,
            Dialect::Luau,
            &HybridRenameOptions::default(),
            |ctx| {
                queries.push(ctx.current_name.clone());
                if ctx.declaration.contains("script.Parent.Parent") {
                    Some("notificationGui".to_owned())
                } else {
                    None
                }
            },
        )
        .expect("top-down hybrid rename must succeed");

        assert_eq!(queries, vec!["v0".to_owned()]);
        assert_eq!(report.resolver_renames, 1);
        assert_eq!(report.heuristic_renames, 3);
        assert!(report.skipped_symbols.is_empty());

        let mut generator = ReadableLuaGenerator::default();
        generator.write_block(&block);
        let output = generator.into_string();
        assert!(output.contains("local notificationGui = script.Parent.Parent"));
        assert!(
            output.contains("local notificationGuiConfiguration = notificationGui.Configuration")
        );
        assert!(
            output.contains("local notificationGuiFrame = notificationGui:FindFirstChildWhichIsA")
        );
        assert!(output.contains("local title = notificationGuiFrame:WaitForChild"));
    }

    #[test]
    fn hybrid_error_display_code_and_source_delegate_cleanly() {
        let heuristic_error = HybridRenameError::from(HeuristicError::UnknownSymbol);
        assert_eq!(heuristic_error.code(), "heuristic/unknown-symbol");
        assert!(!heuristic_error.to_string().is_empty());
        assert!(std::error::Error::source(&heuristic_error).is_some());

        let mut invalid = Parser::default()
            .lua54()
            .parse("goto missing")
            .expect("syntactically valid goto");
        let err = rename_top_down_with_resolver(
            &mut invalid,
            Dialect::Lua54,
            &HybridRenameOptions::default(),
            |_| None,
        )
        .expect_err("unresolved goto must return Analysis error");
        assert!(!err.code().is_empty());
        assert!(!err.to_string().is_empty());
        assert!(std::error::Error::source(&err).is_some());
    }

    #[test]
    fn defer_weak_aliases_hands_bare_root_aliases_to_resolver_and_skips_unsafe_returns() {
        let code = r#"
            local v0 = script
            local v1 = require(script.Parent.Lib)
            local existing = 1
            return v0, v1, existing
        "#;
        let mut block = Parser::default()
            .luau()
            .parse(code)
            .expect("valid Luau test script");
        let options = HybridRenameOptions {
            defer_weak_aliases: true,
            ..HybridRenameOptions::default()
        };
        let report = rename_top_down_with_resolver(&mut block, Dialect::Luau, &options, |ctx| {
            match ctx.current_name.as_str() {
                "v0" => Some("respawnScript".to_owned()),
                // Returning a conflicting name must fail closed into skipped_symbols.
                "v1" => Some("existing".to_owned()),
                _ => None,
            }
        })
        .expect("hybrid rename with deferred weak alias must succeed");

        assert_eq!(report.resolver_renames, 1);
        assert_eq!(report.events[0].new_name, "respawnScript");
        assert_eq!(report.events[0].source, RenameSource::Resolver);
        assert!(!report.skipped_symbols.is_empty());
    }
}
