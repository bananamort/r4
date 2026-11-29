//! Internal rewrite helpers shared by rule passes.

mod expressions_as_statement;
mod preserve_arguments_side_effects;

pub(crate) use expressions_as_statement::{expressions_as_expression, expressions_as_statement};
pub(crate) use preserve_arguments_side_effects::preserve_arguments_side_effects;
