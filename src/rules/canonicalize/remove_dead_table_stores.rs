//! Removal of stores to fields that can never be observed.
//!
//! [`remove_dead_table_stores`] removes `table.field = value` assignments when
//! the table is a *confined* local table (see
//! [`crate::semantic::EscapeAnalysis`]) whose field is never
//! read, and evaluating the assigned value is unobservable: it has no side
//! effects and cannot raise a runtime error.
//!
//! The pass is deliberately conservative. It only fires when every occurrence
//! of the table is a static field access, the table is never captured or
//! reassigned, and it is never read through a dynamic index. Removing the store
//! is then sound: no metatable can be attached (that would require passing the
//! table to another function), no field is observed, and evaluating the value is
//! unobservable.

use crate::nodes::{Block, Expression, Prefix, Statement, Variable};
use crate::process::{DefaultVisitor, Evaluator, NodeProcessor, NodeVisitor};
use crate::semantic::{EscapeAnalysis, SemanticModel};

/// Removes assignments to never-read fields of confined local tables.
///
/// Returns the number of removed assignments.
///
/// ```
/// use r4::{Parser, rules::canonicalize::remove_dead_table_stores};
///
/// let (mut block, model) = Parser::default()
///     .parse_analyzed("local t = {}\nt.x = 1\nreturn 0")
///     .unwrap();
/// assert_eq!(remove_dead_table_stores(&mut block, &model), 1);
/// ```
pub fn remove_dead_table_stores(block: &mut Block, model: &SemanticModel) -> usize {
    let analysis = EscapeAnalysis::analyze(block, model);
    let evaluator = Evaluator::default();

    let mut remover = DeadTableStoreRemover {
        model,
        analysis,
        evaluator,
        removed: 0,
    };
    DefaultVisitor::visit_block(block, &mut remover);
    remover.removed
}

struct DeadTableStoreRemover<'a> {
    model: &'a SemanticModel,
    analysis: EscapeAnalysis,
    evaluator: Evaluator,
    removed: usize,
}

impl DeadTableStoreRemover<'_> {
    fn is_dead_store(&self, statement: &Statement) -> bool {
        match statement {
            Statement::Assign(assignment) => {
                if assignment.variables_len() != 1 || assignment.values_len() != 1 {
                    return false;
                }

                let value = assignment
                    .iter_values()
                    .next()
                    .expect("the assignment was checked to have one value");
                if crate::semantic::has_observable_effect(self.model, &self.evaluator, value) {
                    return false;
                }

                match assignment
                    .iter_variables()
                    .next()
                    .expect("the assignment was checked to have one variable")
                {
                    Variable::Field(field) => {
                        let Prefix::Identifier(identifier) = field.get_prefix() else {
                            return false;
                        };
                        let Some(symbol) = self.model.resolve_identifier(identifier) else {
                            return false;
                        };
                        self.field_is_dead(symbol, field.get_field().get_name())
                    }
                    Variable::Index(index) => {
                        let Prefix::Identifier(identifier) = index.get_prefix() else {
                            return false;
                        };
                        let Some(symbol) = self.model.resolve_identifier(identifier) else {
                            return false;
                        };
                        let Some(name) = string_literal(index.get_index()) else {
                            return false;
                        };
                        self.field_is_dead(symbol, &name)
                    }
                    Variable::Identifier(_) => false,
                }
            }
            Statement::Function(function) => {
                let name = function.get_name();
                let field = match (name.get_field_names().as_slice(), name.get_method()) {
                    ([field], None) => field,
                    ([], Some(method)) => method,
                    _ => return false,
                };
                let Some(symbol) = self.model.resolve_identifier(name.get_name()) else {
                    return false;
                };
                self.field_is_dead(symbol, field.get_name())
            }
            _ => false,
        }
    }

    fn field_is_dead(&self, symbol: crate::semantic::SymbolId, name: &str) -> bool {
        self.analysis.is_confined_table(self.model, symbol)
            && !self.analysis.has_dynamic_read(symbol)
            && !self.analysis.is_field_read(symbol, name)
    }
}

impl NodeProcessor for DeadTableStoreRemover<'_> {
    fn process_block(&mut self, block: &mut Block) {
        let mut statements = block.take_statements();
        statements.retain(|statement| {
            if self.is_dead_store(statement) {
                self.removed += 1;
                false
            } else {
                true
            }
        });
        block.set_statements(statements);
    }
}

fn string_literal(expression: &Expression) -> Option<String> {
    match expression {
        Expression::String(string) => std::str::from_utf8(string.get_value())
            .ok()
            .map(str::to_owned),
        _ => None,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::{analyze_with_tokens, generate};

    #[test]
    fn removes_stores_to_never_read_fields() {
        let (mut block, model) = analyze_with_tokens("local t = {}\nt.a = 1\nreturn t.b");

        let removed = remove_dead_table_stores(&mut block, &model);

        assert_eq!(removed, 1);
        let output = generate(&block);
        assert!(!output.contains("t.a = 1"), "unexpected: {output}");
    }

    #[test]
    fn keeps_stores_to_escaping_tables() {
        let (mut block, model) = analyze_with_tokens("local t = {}\nt.a = 1\nreturn t");

        let removed = remove_dead_table_stores(&mut block, &model);

        assert_eq!(removed, 0, "an escaping table may be observed elsewhere");
    }

    #[test]
    fn removes_dead_direct_field_function_stores() {
        let (mut block, model) =
            analyze_with_tokens("local t = {}\nfunction t.foo() end\nreturn 0");

        let removed = remove_dead_table_stores(&mut block, &model);

        assert_eq!(removed, 1);
        assert!(!generate(&block).contains("function t.foo"));
    }

    #[test]
    fn removes_dead_direct_method_function_stores() {
        let (mut block, model) =
            analyze_with_tokens("local t = {}\nfunction t:foo() end\nreturn 0");

        let removed = remove_dead_table_stores(&mut block, &model);

        assert_eq!(removed, 1);
        assert!(!generate(&block).contains("function t:foo"));
    }

    #[test]
    fn keeps_function_stores_to_read_fields() {
        let (mut block, model) =
            analyze_with_tokens("local t = {}\nfunction t.foo() end\nreturn t.foo");

        let removed = remove_dead_table_stores(&mut block, &model);

        assert_eq!(removed, 0);
        assert!(generate(&block).contains("function t.foo"));
    }

    #[test]
    fn keeps_function_stores_when_the_body_exposes_the_table() {
        let (mut block, model) =
            analyze_with_tokens("local t = {}\nfunction t.foo() return t end\nreturn 0");

        let removed = remove_dead_table_stores(&mut block, &model);

        assert_eq!(removed, 0, "the body can expose the table");
    }
}
