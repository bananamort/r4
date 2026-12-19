//! Independent vs. dependent classification of unresolved bindings.
//!
//! Unresolved bindings whose declarations do not reference any other
//! unresolved upstream local can be resolved in any order (or in parallel
//! before a top-down pass). Bindings that reference an unresolved upstream
//! local stay in [`BindingDependencies::dependent`] so downstream heuristics
//! or resolvers see the upstream name first.

use std::collections::HashSet;

use crate::nodes::Block;
use crate::rules::rename::variables::validate_identifiers;
use crate::semantic::{SemanticModel, SymbolId};

use super::context::UsageIndex;
use super::{resolved_symbol_set, HeuristicError, HeuristicOptions};

/// An unresolved binding whose declaration references at least one other
/// unresolved upstream local binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependentBinding {
    /// The unresolved downstream symbol.
    pub symbol: SymbolId,
    /// Unresolved upstream local symbols referenced by `symbol`'s declaration.
    pub depends_on: Vec<SymbolId>,
}

/// Partition of unresolved bindings into independent and dependent groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BindingDependencies {
    /// Unresolved bindings with no unresolved upstream dependencies.
    pub independent: Vec<SymbolId>,
    /// Unresolved bindings that depend on one or more unresolved upstream locals.
    pub dependent: Vec<DependentBinding>,
}

/// Classifies all renamable non-global symbols that heuristics leave unresolved
/// into [`BindingDependencies::independent`] and [`BindingDependencies::dependent`].
pub fn classify_unresolved_bindings(
    block: &Block,
    model: &SemanticModel,
    options: &HeuristicOptions,
) -> Result<BindingDependencies, HeuristicError> {
    validate_identifiers(block, model)?;
    let usage_index = UsageIndex::build(block, model);
    let resolved = resolved_symbol_set(block, model, options);

    let unresolved_order: Vec<SymbolId> = usage_index
        .declaration_order()
        .iter()
        .copied()
        .filter(|symbol| !resolved.contains(symbol))
        .collect();
    let unresolved_set: HashSet<SymbolId> = unresolved_order.iter().copied().collect();

    let mut result = BindingDependencies::default();
    for symbol in unresolved_order {
        let depends_on: Vec<SymbolId> = usage_index
            .declaration_refs(symbol)
            .iter()
            .copied()
            .filter(|dep| *dep != symbol && unresolved_set.contains(dep))
            .collect();
        if depends_on.is_empty() {
            result.independent.push(symbol);
        } else {
            result
                .dependent
                .push(DependentBinding { symbol, depends_on });
        }
    }

    Ok(result)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::analyze_luau_with_tokens;

    fn named(model: &SemanticModel, name: &str) -> SymbolId {
        model
            .symbols
            .iter()
            .find(|symbol| symbol.name == name)
            .unwrap_or_else(|| panic!("no symbol named `{name}`"))
            .id
    }

    #[test]
    fn partitions_independent_and_dependent_unresolved_bindings() {
        let code = r#"
            local Players = game:GetService("Players")
            local v0 = script.Parent.Parent
            local v1 = require(script.Parent.Shared)
            local v2 = v0.Configuration
            local v3 = v0:FindFirstChildWhichIsA("Frame")
            local v4 = v2:FindFirstChildWhichIsA("TextLabel")
            local v5 = Players.LocalPlayer
            return v0, v1, v2, v3, v4, v5
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let deps = classify_unresolved_bindings(&block, &model, &HeuristicOptions::default())
            .expect("classification must succeed");

        let v0 = named(&model, "v0");
        let v1 = named(&model, "v1");
        let v2 = named(&model, "v2");
        let v3 = named(&model, "v3");
        let v4 = named(&model, "v4");

        assert_eq!(deps.independent, vec![v0, v1]);
        assert_eq!(
            deps.dependent,
            vec![
                DependentBinding {
                    symbol: v2,
                    depends_on: vec![v0],
                },
                DependentBinding {
                    symbol: v3,
                    depends_on: vec![v0],
                },
                DependentBinding {
                    symbol: v4,
                    depends_on: vec![v2],
                },
            ]
        );
    }

    #[test]
    fn tracks_multi_return_dependencies_iife_bindings_and_resolved_root_aliases() {
        let code = r#"
            local script = script
            local v0 = script.Parent
            local function helper(x)
                return x, x
            end
            local ok, result = helper(v0)
            local wrapped = (function()
                local inner = v0.Child
                return inner
            end)()
            return ok, result, wrapped
        "#;
        let (block, model) = analyze_luau_with_tokens(code);
        let deps = classify_unresolved_bindings(&block, &model, &HeuristicOptions::default())
            .expect("classification must succeed");

        let script_sym = model
            .symbols
            .iter()
            .find(|symbol| {
                symbol.kind == crate::semantic::SymbolKind::Local && symbol.name == "script"
            })
            .expect("local `script` symbol")
            .id;
        let v0 = named(&model, "v0");
        let helper = named(&model, "helper");
        let ok = named(&model, "ok");
        let result = named(&model, "result");
        let inner = named(&model, "inner");

        assert!(deps.independent.contains(&script_sym));
        assert!(deps.dependent.contains(&DependentBinding {
            symbol: v0,
            depends_on: vec![script_sym],
        }));
        assert!(deps.dependent.contains(&DependentBinding {
            symbol: ok,
            depends_on: vec![helper, v0],
        }));
        assert!(deps.dependent.contains(&DependentBinding {
            symbol: result,
            depends_on: vec![helper, v0],
        }));
        assert!(deps.dependent.contains(&DependentBinding {
            symbol: inner,
            depends_on: vec![v0],
        }));
    }
}
