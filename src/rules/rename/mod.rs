//! Renaming passes and shared identifier allocation.
//!
//! This module groups every rule that changes identifier spellings:
//!
//! * [`variables`] renames local variables, parameters, iteration variables,
//!   captured upvalues and explicitly targeted symbols.
//! * [`table_fields`] renames the static fields of confined local tables.
//! * [`heuristics`] names locals from covered Roblox/Lua syntax patterns.
//! * [`globals`] lists the standard Lua and Roblox host globals.
//! * [`NameGenerator`] allocates identifiers for these passes and for other
//!   rewriting rules.
//!
//! Conflict checking is private to this module so every renaming pass shares the
//! same soundness proof.

mod conflicts;
mod lexicon;
mod lexicon_data;
mod name_generator;
mod sanitize;

pub mod globals;
pub mod heuristics;
pub mod table_fields;
pub mod variables;

pub use globals::{DEFAULT as DEFAULT_GLOBALS, ROBLOX as ROBLOX_GLOBALS};
pub use name_generator::{NameGenerator, NameGeneratorError};
