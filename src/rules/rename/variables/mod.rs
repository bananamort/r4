//! Variable, parameter, iteration and explicit-symbol renaming.

mod rename;

pub use rename::{
    rename_symbol, rename_symbol_with_options, rename_variables, rename_variables_with_options,
    RenameError, RenameOptions, RenameSymbolError,
};
