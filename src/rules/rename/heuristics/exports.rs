//! Pure top-level function module export inference.
//!
//! Infers a binding name solely when a chunk returns either a pure table of
//! functions (`return { HandleClick = v0 }`) or an immutable local table
//! populated strictly with top-level functions (`local M = {}; M.HandleClick = v0; return M`).
//! Mixed descriptor tables, non-function fields, nested assignments,
//! overwritten keys, ambiguous aliases, generic keys, API names, reserved
//! globals, and strings rejected by [`sanitize`](super::sanitize) all fail
//! closed.

use std::collections::{HashMap, HashSet};

use crate::nodes::{
    Block, Expression, LastStatement, Statement, TableEntry, TableExpression, Variable,
};
use crate::rules::rename::globals::ENVIRONMENT_NAME;
use crate::semantic::{SemanticModel, SymbolId, SymbolKind};

use super::exact::catalog::{is_roblox_api_event, is_roblox_api_method, is_roblox_api_property};
use super::exact::stdlib::is_reserved_global_name;
use super::names;
use super::support::{
    constant_string, direct_identifier, unwrap_expression, variable_member_access,
};
use super::HeuristicOptions;

const GENERIC_EXPORT_NAMES: &[&str] = &[
    "callback",
    "class",
    "classname",
    "data",
    "default",
    "func",
    "handler",
    "index",
    "init",
    "input",
    "interface",
    "item",
    "key",
    "load",
    "main",
    "module",
    "name",
    "next",
    "output",
    "parent",
    "private",
    "public",
    "result",
    "self",
    "service",
    "story",
    "system",
    "target",
    "type",
    "value",
];

const REJECTED_EXPORT_NAMES: &[&str] = &[
    "billboardgui",
    "bindableevent",
    "bindablefunction",
    "boolvalue",
    "brickcolorvalue",
    "cframevalue",
    "char",
    "character",
    "classname",
    "color3value",
    "folder",
    "frame",
    "game",
    "humanoid",
    "imagebutton",
    "imagelabel",
    "instance",
    "intvalue",
    "localplayer",
    "localscript",
    "meshpart",
    "model",
    "modulescript",
    "name",
    "numbervalue",
    "objectvalue",
    "origin",
    "parent",
    "part",
    "player",
    "position",
    "ray",
    "rayvalue",
    "remoteevent",
    "remotefunction",
    "root",
    "screengui",
    "script",
    "scrollingframe",
    "sound",
    "starterplayer",
    "stringvalue",
    "surfacegui",
    "textbutton",
    "textlabel",
    "valuebase",
    "vector3value",
    "workspace",
];

/// Read-only index of unambiguous pure top-level function exports in a chunk.
#[derive(Default)]
pub(crate) struct ExportIndex {
    top_level_functions: HashSet<SymbolId>,
    exports: HashMap<SymbolId, Vec<String>>,
}

impl ExportIndex {
    pub(crate) fn build(block: &Block, model: &SemanticModel) -> Self {
        let mut index = Self::default();
        index.collect_top_level_functions(block, model);

        let Some(LastStatement::Return(ret)) = block.get_last_statement() else {
            return index;
        };
        let mut values = ret.iter_expressions();
        let Some(first) = values.next() else {
            return index;
        };
        if values.next().is_some() {
            return index;
        }

        match unwrap_expression(first) {
            Expression::Table(table) => index.collect_return_table(table, model),
            Expression::Identifier(identifier) => {
                let Some(module_symbol) = model.resolve_identifier(identifier) else {
                    return index;
                };
                if model.symbol(module_symbol).kind != SymbolKind::Global
                    && model.try_is_immutable(module_symbol) == Some(true)
                {
                    index.collect_module_table(block, model, module_symbol);
                }
            }
            _ => {}
        }

        index
    }

    pub(crate) fn inferred_export_name(
        &self,
        symbol: SymbolId,
        model: &SemanticModel,
        options: &HeuristicOptions,
    ) -> Option<String> {
        if !self.top_level_functions.contains(&symbol) {
            return None;
        }
        let fields = self.exports.get(&symbol)?;
        if fields.is_empty() {
            return None;
        }
        let mut agreed: Option<String> = None;
        for field in fields {
            if field.len() < 4
                || field.starts_with('_')
                || is_roblox_api_property(field)
                || is_roblox_api_method(field)
                || is_roblox_api_event(field)
            {
                return None;
            }
            let normalized = normalize_alnum(field);
            if normalized.is_empty() || is_rejected_export_key(&normalized) {
                return None;
            }
            let formatted = names::format_text(field, options.naming_style)?;
            if formatted == ENVIRONMENT_NAME
                || is_reserved_global_name(&formatted, model.dialect())
                || is_rejected_export_key(&normalize_alnum(&formatted))
            {
                return None;
            }
            match &agreed {
                Some(existing) if existing != &formatted => return None,
                Some(_) => {}
                None => agreed = Some(formatted),
            }
        }
        agreed
    }

    fn collect_top_level_functions(&mut self, block: &Block, model: &SemanticModel) {
        for statement in block.iter_statements() {
            match statement {
                Statement::LocalFunction(function) => {
                    let Some(symbol) = model.resolve_identifier(function.get_identifier()) else {
                        continue;
                    };
                    if is_immutable_renamable(model, symbol) {
                        self.top_level_functions.insert(symbol);
                    }
                }
                Statement::LocalAssign(assignment) => {
                    for (variable, value) in
                        assignment.iter_variables().zip(assignment.iter_values())
                    {
                        if !matches!(unwrap_expression(value), Expression::Function(_)) {
                            continue;
                        }
                        let Some(symbol) = model.resolve_identifier(variable.get_identifier())
                        else {
                            continue;
                        };
                        if is_immutable_renamable(model, symbol) {
                            self.top_level_functions.insert(symbol);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn collect_return_table(&mut self, table: &TableExpression, model: &SemanticModel) {
        let mut tracker = ExportTableTracker::default();
        if !tracker.record_table(table, model, &self.top_level_functions) {
            return;
        }
        tracker.flush_into(&mut self.exports);
    }

    fn collect_module_table(
        &mut self,
        block: &Block,
        model: &SemanticModel,
        module_symbol: SymbolId,
    ) {
        let mut tracker = ExportTableTracker::default();
        let mut saw_table_init = false;

        for statement in block.iter_statements() {
            match statement {
                Statement::LocalAssign(assignment) => {
                    for (index, variable) in assignment.iter_variables().enumerate() {
                        if model.resolve_identifier(variable.get_identifier())
                            != Some(module_symbol)
                        {
                            continue;
                        }
                        let Some(value) = assignment.iter_values().nth(index) else {
                            return;
                        };
                        let Expression::Table(table) = unwrap_expression(value) else {
                            return;
                        };
                        saw_table_init = true;
                        if !tracker.record_table(table, model, &self.top_level_functions) {
                            return;
                        }
                    }
                }
                Statement::Assign(assignment) => {
                    for (index, variable) in assignment.iter_variables().enumerate() {
                        let Some(prefix) = variable_prefix(variable) else {
                            continue;
                        };
                        let Some(base_id) = direct_identifier(prefix) else {
                            continue;
                        };
                        if model.resolve_identifier(base_id) != Some(module_symbol) {
                            continue;
                        }
                        let Some((_, field)) = variable_member_access(variable) else {
                            return;
                        };
                        let Some(value) = assignment.iter_values().nth(index) else {
                            return;
                        };
                        if !tracker.record_value(field, value, model, &self.top_level_functions) {
                            return;
                        }
                    }
                }
                Statement::Function(function) => {
                    let name = function.get_name();
                    if model.resolve_identifier(name.get_name()) != Some(module_symbol) {
                        continue;
                    }
                    if name.has_method() {
                        return;
                    }
                    let [field] = name.get_field_names().as_slice() else {
                        return;
                    };
                    tracker.mark_seen(field.get_name().clone());
                }
                _ => {}
            }
        }

        if saw_table_init {
            tracker.flush_into(&mut self.exports);
        }
    }
}

#[derive(Default)]
struct ExportTableTracker {
    seen_fields: HashSet<String>,
    conflicted_fields: HashSet<String>,
    entries: Vec<(String, SymbolId)>,
}

impl ExportTableTracker {
    fn record_table(
        &mut self,
        table: &TableExpression,
        model: &SemanticModel,
        top_level_functions: &HashSet<SymbolId>,
    ) -> bool {
        for entry in table.iter_entries() {
            let (field, value) = match entry {
                TableEntry::Field(field_entry) => (
                    field_entry.get_field().get_name().clone(),
                    field_entry.get_value(),
                ),
                TableEntry::Index(index_entry) => {
                    let Some(key) = constant_string(index_entry.get_key()) else {
                        return false;
                    };
                    (key, index_entry.get_value())
                }
                TableEntry::Value(_) => return false,
            };
            if !self.record_value(field, value, model, top_level_functions) {
                return false;
            }
        }
        true
    }

    fn record_value(
        &mut self,
        field: String,
        value: &Expression,
        model: &SemanticModel,
        top_level_functions: &HashSet<SymbolId>,
    ) -> bool {
        let symbol = match unwrap_expression(value) {
            Expression::Function(_) => None,
            Expression::Identifier(identifier) => {
                let Some(symbol) = model.resolve_identifier(identifier) else {
                    return false;
                };
                if !top_level_functions.contains(&symbol) {
                    return false;
                }
                Some(symbol)
            }
            _ => return false,
        };
        if !self.seen_fields.insert(field.clone()) {
            self.conflicted_fields.insert(field);
            return true;
        }
        if let Some(symbol) = symbol {
            self.entries.push((field, symbol));
        }
        true
    }

    fn mark_seen(&mut self, field: String) {
        if !self.seen_fields.insert(field.clone()) {
            self.conflicted_fields.insert(field);
        }
    }

    fn flush_into(self, exports: &mut HashMap<SymbolId, Vec<String>>) {
        for (field, symbol) in self.entries {
            if self.conflicted_fields.contains(&field) {
                continue;
            }
            let entry = exports.entry(symbol).or_default();
            if !entry.contains(&field) {
                entry.push(field);
            }
        }
    }
}

fn variable_prefix(variable: &Variable) -> Option<&crate::nodes::Prefix> {
    match variable {
        Variable::Field(field) => Some(field.get_prefix()),
        Variable::Index(index) => Some(index.get_prefix()),
        Variable::Identifier(_) => None,
    }
}

fn is_immutable_renamable(model: &SemanticModel, symbol: SymbolId) -> bool {
    let Some(info) = model.try_symbol(symbol) else {
        return false;
    };
    info.kind != SymbolKind::Global
        && !info.is_implicit()
        && info.name != ENVIRONMENT_NAME
        && info.name != "_"
        && model.try_is_immutable(symbol) == Some(true)
}

fn normalize_alnum(input: &str) -> String {
    input
        .bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|byte| char::from(byte.to_ascii_lowercase()))
        .collect()
}

fn is_rejected_export_key(normalized: &str) -> bool {
    GENERIC_EXPORT_NAMES.binary_search(&normalized).is_ok()
        || REJECTED_EXPORT_NAMES.binary_search(&normalized).is_ok()
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::analyze_luau_with_tokens;
    use crate::{Dialect, Parser};

    fn named(model: &SemanticModel, name: &str) -> SymbolId {
        model
            .symbols
            .iter()
            .find(|symbol| symbol.kind == SymbolKind::Local && symbol.name == name)
            .unwrap_or_else(|| panic!("no local named `{name}`"))
            .id
    }

    fn export_name(code: &str, name: &str) -> Option<String> {
        let (block, model) = analyze_luau_with_tokens(code);
        let index = ExportIndex::build(&block, &model);
        index.inferred_export_name(named(&model, name), &model, &HeuristicOptions::default())
    }

    #[test]
    fn export_rejection_lists_are_strictly_sorted() {
        assert!(GENERIC_EXPORT_NAMES
            .windows(2)
            .all(|pair| pair[0] < pair[1]));
        assert!(REJECTED_EXPORT_NAMES
            .windows(2)
            .all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn pure_top_level_function_export_tables_infer_names() {
        assert_eq!(
            export_name(
                "local function v0() end\nreturn { HandleClick = v0, Helper = function() end }",
                "v0",
            )
            .as_deref(),
            Some("handleClick")
        );
        assert_eq!(
            export_name(
                "local v0 = function() end\nlocal M = {}\nM.ComputeScore = v0\nreturn M",
                "v0",
            )
            .as_deref(),
            Some("computeScore")
        );
        assert_eq!(
            export_name(
                "local function v0() end\nlocal M = { HandleClick = v0 }\nreturn M",
                "v0",
            )
            .as_deref(),
            Some("handleClick")
        );
        assert_eq!(
            export_name(
                "local function v0() end\nlocal M = {}\nM[\"ComputeScore\"] = v0\nreturn M",
                "v0",
            )
            .as_deref(),
            Some("computeScore")
        );
    }

    #[test]
    fn mixed_overwritten_nested_and_mutable_exports_fail_closed() {
        for code in [
            "local controls = {}\nlocal function fn() end\nreturn { controls = controls, render = fn }",
            "local function fn() end\nreturn { HandleClick = fn, event = \"Heartbeat\" }",
            "local function fn() end\nreturn { [key] = fn, HandleClick = fn }",
            "local function fn() end\nreturn { fn, HandleClick = fn }",
            "local function fn() end\nlocal M = { controls = {} }\nM.HandleClick = fn\nreturn M",
            "local function fn() end\nlocal M = {}\nM.event = \"Heartbeat\"\nM.HandleClick = fn\nreturn M",
            "local function fn() end\nlocal M = {}\nM[dynKey] = fn\nreturn M",
            "local function fn() end\nlocal M = {}\nM.HandleClick = fn\nM.event = nil\nreturn M",
            "local function fn() end\nlocal M = {}\nM.HandleClick, M.Other = fn\nreturn M",
            "local function fn() end\nlocal M = require(\"./base\")\nM.HandleClick = fn\nreturn M",
            "local function fn() end\nlocal other = function() end\nreturn { HandleClick = fn, HandleClick = other }",
            "local function fn() end\nlocal other = function() end\nlocal M = {}\nM.HandleClick = fn\nM.HandleClick = other\nreturn M",
            "local function fn() end\nlocal M = {}\nM.HandleClick = fn\nfunction M.HandleClick() end\nreturn M",
            "local function fn() end\nlocal M = {}\nfunction M:Method() end\nM.HandleClick = fn\nreturn M",
            "local function fn() end\nlocal M = {}\nfunction M.Sub.Helper() end\nM.HandleClick = fn\nreturn M",
            "local function fn() end\nreturn { FirstName = fn, SecondName = fn }",
            "local function fn() end\nlocal M = {}\nif cond then M.HandleClick = fn end\nreturn M",
            "local function fn() end\nfn = function() end\nreturn { HandleClick = fn }",
        ] {
            assert_eq!(export_name(code, "fn"), None, "`{code}` must fail closed");
        }
    }

    #[test]
    fn generic_api_root_obfuscated_and_default_reserved_export_keys_fail_closed() {
        for key in [
            "Run",
            "_Internal",
            "Parent",
            "Name",
            "CallBack",
            "call_back",
            "Story",
            "System",
            "Game",
            "Workspace",
            "Script",
            "Frame",
            "TextButton",
            "lIlIlI",
            "faiwtlwexu",
            "FindFirstChild",
            "Health",
            "Touched",
        ] {
            let code = format!("local function fn() end\nreturn {{ [\"{key}\"] = fn }}");
            assert_eq!(export_name(&code, "fn"), None, "`{key}` must fail closed");
        }

        for key in ["Load", "Unpack", "Wait", "Spawn", "Delay", "Tick", "Table"] {
            let code = format!("local function fn() end\nreturn {{ {key} = fn }}");
            let (block, model) = Parser::default()
                .dialect(Dialect::Default)
                .parse_analyzed(&code)
                .expect("valid default-dialect export");
            let index = ExportIndex::build(&block, &model);
            assert_eq!(
                index.inferred_export_name(
                    named(&model, "fn"),
                    &model,
                    &HeuristicOptions::default(),
                ),
                None,
                "`{key}` must be reserved in Dialect::Default"
            );
        }
    }
}
