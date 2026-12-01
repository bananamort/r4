//! Renaming of keys on confined local tables.
//!
//! [`rename_table_fields`] renames every statically visible field of every
//! *confined* local table (see [`EscapeAnalysis`](crate::semantic::EscapeAnalysis))
//! to a short generated identifier, independently for each table. A table is
//! eligible only when it never escapes, is never captured or reassigned, has no
//! dynamic reads or writes, and its constructor has no computed index key.
//! Those restrictions make the field namespace private to the table, so changing
//! its spelling cannot be observed by other code.
//!
//! Only keys directly owned by the table are rewritten:
//!
//! * constructor entries (`field = value` and static string entries such as
//!   `["field"] = value`),
//! * direct field reads, writes and calls (`t.field`, `(t).field`,
//!   `((t)).field`, `t.field = value`, `t.field += value`, `t.field()`),
//! * direct static string indexes (`t["field"]`, `t["field"] += value`),
//! * function statement names (`function t.field()` and `function t:method()`).
//!
//! Nested accesses are not flattened: in `t.nested.inner` only `nested` belongs
//! to `t`; `inner` belongs to the value stored in `t.nested`. Likewise, in
//! `function t.nested.inner()` only `nested` is rewritten.
//!
//! Automatic renaming only considers static keys that are valid Lua
//! identifiers. Static string keys that are not valid identifiers (for example
//! `["foo-bar"]` or `["1"]`) are left untouched and remain reserved, so a
//! generated name can never collide with them. [`rename_table_field`] can
//! target such a key explicitly by passing its exact string value.
//!
//! The targeted APIs validate every identifier in the block against the
//! semantic model before mutating the AST. A stale or mismatched model is
//! rejected with [`RenameTableFieldError::UnresolvedIdentifier`] instead of
//! changing only part of the tree.

mod rename;

use std::fmt;

pub use rename::{
    rename_table_field, rename_table_field_with_options, rename_table_fields,
    rename_table_fields_with_options,
};

/// Options controlling table-field renaming.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableFieldRenameOptions {
    /// Additional names that generated field identifiers must avoid on every
    /// table.
    pub reserved_names: Vec<String>,
}

/// An error produced while renaming every field of all confined tables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameTableFieldsError {
    /// The tree does not match the model: an identifier is unbound.
    UnresolvedIdentifier {
        /// The unbound identifier.
        name: String,
    },
}

impl RenameTableFieldsError {
    /// Returns a stable machine readable code for this error.
    pub fn code(&self) -> &'static str {
        match self {
            RenameTableFieldsError::UnresolvedIdentifier { .. } => {
                "rename-table-fields/unresolved-identifier"
            }
        }
    }
}

impl fmt::Display for RenameTableFieldsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameTableFieldsError::UnresolvedIdentifier { name } => {
                write!(f, "identifier `{name}` is not bound in the semantic model")
            }
        }
    }
}

impl std::error::Error for RenameTableFieldsError {}

/// An error produced while renaming one field of one table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameTableFieldError {
    /// The requested name is not a valid Lua identifier.
    UnsupportedIdentifier {
        /// The requested name.
        name: String,
    },
    /// The symbol is not part of the semantic model.
    UnknownSymbol,
    /// The symbol was synthesized by analysis and has no declaration.
    ImplicitSymbol,
    /// The symbol is not a confined local table whose keys can be renamed
    /// independently.
    NotConfinedTable,
    /// The field does not occur statically on the table.
    MissingField {
        /// The requested field.
        field: String,
    },
    /// The requested name is already a key on the table or is reserved by the
    /// caller.
    Conflict {
        /// The conflicting name.
        name: String,
    },
    /// The tree does not match the model: an identifier is unbound.
    UnresolvedIdentifier {
        /// The unbound identifier.
        name: String,
    },
}

impl RenameTableFieldError {
    /// Returns a stable machine readable code for this error.
    pub fn code(&self) -> &'static str {
        match self {
            RenameTableFieldError::UnsupportedIdentifier { .. } => {
                "rename-table-field/unsupported-identifier"
            }
            RenameTableFieldError::UnknownSymbol => "rename-table-field/unknown-symbol",
            RenameTableFieldError::ImplicitSymbol => "rename-table-field/implicit-symbol",
            RenameTableFieldError::NotConfinedTable => "rename-table-field/not-confined-table",
            RenameTableFieldError::MissingField { .. } => "rename-table-field/missing-field",
            RenameTableFieldError::Conflict { .. } => "rename-table-field/conflict",
            RenameTableFieldError::UnresolvedIdentifier { .. } => {
                "rename-table-field/unresolved-identifier"
            }
        }
    }
}

impl fmt::Display for RenameTableFieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameTableFieldError::UnsupportedIdentifier { name } => {
                write!(f, "`{name}` is not a valid identifier")
            }
            RenameTableFieldError::UnknownSymbol => write!(f, "the symbol is not in the model"),
            RenameTableFieldError::ImplicitSymbol => {
                write!(f, "the symbol has no declaration to rename")
            }
            RenameTableFieldError::NotConfinedTable => {
                write!(f, "the symbol is not a confined local table")
            }
            RenameTableFieldError::MissingField { field } => {
                write!(f, "the table has no static field named `{field}`")
            }
            RenameTableFieldError::Conflict { name } => write!(
                f,
                "renaming to `{name}` would conflict with an existing table key"
            ),
            RenameTableFieldError::UnresolvedIdentifier { name } => {
                write!(f, "identifier `{name}` is not bound in the semantic model")
            }
        }
    }
}

impl std::error::Error for RenameTableFieldError {}
