//! Conservative escape and locality analysis for local values.
//!
//! [`EscapeAnalysis`] answers whether a local symbol can be observed outside
//! the expressions that only read its fields: whether it is ever passed to a
//! function, returned, stored elsewhere, compared, indexed dynamically or
//! captured. A local table that never escapes is *confined*, and the stores to
//! its never-read fields can be removed soundly (see
//! [`remove_dead_table_stores`](crate::rules::canonicalize::remove_dead_table_stores)).
//!
//! The analysis over-approximates escape: anything it does not understand marks
//! the symbol as escaping. It never claims a table is confined unless every
//! occurrence is a static field access, so it can only miss optimizations,
//! never remove a live store.

use std::collections::{HashMap, HashSet};

use crate::nodes::{
    Arguments, AssignStatement, Block, CompoundAssignStatement, Expression, ExpressionType,
    FieldExpression, FunctionCall, FunctionName, Identifier, IfExpression, IfStatement,
    IndexExpression, InterpolatedStringExpression, LastStatement, NumericForStatement, Prefix,
    Statement, TableEntry, TableExpression, Type, TypeDeclarationStatement, TypeParameter,
    UnaryExpression, Variable, VariableAssignment, VariadicArgumentType,
};
use crate::process::{DefaultVisitor, Evaluator, LuaValue, NodeProcessor, NodeVisitor};

use super::{SemanticModel, SymbolId, SymbolKind};

/// What the escape analysis learned about one local symbol.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SymbolEscape {
    /// Whether the symbol is initialized from a table constructor.
    pub is_table: bool,
    /// Whether the symbol may be observed as a value by other code.
    ///
    /// This includes plain local copies (`local b = a`), which are recorded in
    /// [`Self::local_copies`]; consumers that can reason about copies (such as
    /// the static linker) should use [`Self::hard_escapes`] instead.
    pub escapes: bool,
    /// Number of occurrences that genuinely expose the symbol: arguments,
    /// returns, comparisons, call targets and method calls.
    pub hard_escapes: usize,
    /// Number of plain local copies (`local b = a`).
    pub local_copies: usize,
    /// Whether the symbol is read through a non-static index (`t[expr]`).
    pub has_dynamic_read: bool,
    /// Whether the symbol is written through a non-static index (`t[expr] = v`).
    pub has_dynamic_write: bool,
    /// The statically known field names read from the symbol.
    pub field_reads: HashSet<String>,
    /// The statically known field names written on the symbol.
    pub field_writes: HashSet<String>,
}

/// The result of analyzing a block.
#[derive(Clone, Debug, Default)]
pub struct EscapeAnalysis {
    symbols: HashMap<SymbolId, SymbolEscape>,
    computed_table_keys: HashSet<SymbolId>,
    exposed_globals: HashSet<SymbolId>,
    global_environment_open: bool,
}

impl EscapeAnalysis {
    /// Analyzes `block` against `model`.
    pub fn analyze(block: &Block, model: &SemanticModel) -> Self {
        let mut analyzer = EscapeAnalyzer {
            model,
            symbols: HashMap::new(),
            computed_table_keys: HashSet::new(),
            evaluator: Evaluator::for_dialect(model.dialect()),
            environment_written: false,
        };
        analyzer.analyze_block(block);
        let exposed_globals = collect_exposed_globals(&analyzer.symbols, model);
        let global_environment_open =
            global_environment_is_open(&analyzer.symbols, model, analyzer.environment_written);
        Self {
            symbols: analyzer.symbols,
            computed_table_keys: analyzer.computed_table_keys,
            exposed_globals,
            global_environment_open,
        }
    }

    /// Returns the global symbols whose table an occurrence can mutate or expose.
    ///
    /// A global is exposed when it, or an immutable alias of it, is escaped as a
    /// value, written through a dynamic index, or has a field written. Consumers
    /// that rely on a global still denoting a standard-library table (for
    /// example [`call_is_pure`](super::call_is_pure)) require its absence.
    #[inline]
    pub fn exposed_globals(&self) -> &HashSet<SymbolId> {
        &self.exposed_globals
    }

    /// Returns whether the block can replace globals through a route it cannot
    /// attribute to a specific name.
    ///
    /// True when a write reaches the environment table, source is loaded and run,
    /// the environment is changed, or an upvalue is swapped through `debug`.
    /// Loading a module is not such a route; its contents belong to the
    /// whole-program build.
    #[inline]
    pub fn global_environment_is_open(&self) -> bool {
        self.global_environment_open
    }

    /// Returns the information collected for `symbol`, if any occurrence was
    /// seen.
    #[inline]
    pub fn info(&self, symbol: SymbolId) -> Option<&SymbolEscape> {
        self.symbols.get(&symbol)
    }

    /// Returns whether the symbol is a local table that never escapes and is
    /// never captured or reassigned.
    pub fn is_confined_table(&self, model: &SemanticModel, symbol: SymbolId) -> bool {
        let Some(info) = self.symbols.get(&symbol) else {
            return false;
        };
        info.is_table
            && !info.escapes
            && !self.has_computed_constructor_key(symbol)
            && !model.symbol(symbol).is_captured()
            && model.is_immutable(symbol)
    }

    /// Returns whether the local table constructor for `symbol` contains a key
    /// that can alias a string field at runtime.
    ///
    /// Static strings such as `["health"]`, including foldable string
    /// expressions, and provably pure non-string primitive keys such as `[1]`
    /// or `[true]` do not set this flag. Calls, identifiers, `nil`, tables,
    /// functions and other opaque keys do.
    pub fn has_computed_constructor_key(&self, symbol: SymbolId) -> bool {
        self.computed_table_keys.contains(&symbol)
    }

    /// Returns whether the field `name` of `symbol` is read as a value.
    pub fn is_field_read(&self, symbol: SymbolId, name: &str) -> bool {
        self.symbols
            .get(&symbol)
            .map(|info| info.field_reads.contains(name))
            .unwrap_or(false)
    }

    /// Returns whether `symbol` is read through a dynamic index.
    pub fn has_dynamic_read(&self, symbol: SymbolId) -> bool {
        self.symbols
            .get(&symbol)
            .map(|info| info.has_dynamic_read)
            .unwrap_or(false)
    }

    /// Returns whether `symbol` is written through a dynamic index.
    pub fn has_dynamic_write(&self, symbol: SymbolId) -> bool {
        self.symbols
            .get(&symbol)
            .map(|info| info.has_dynamic_write)
            .unwrap_or(false)
    }

    /// Returns whether `symbol` may escape.
    pub fn escapes(&self, symbol: SymbolId) -> bool {
        self.symbols
            .get(&symbol)
            .map(|info| info.escapes)
            .unwrap_or(false)
    }

    /// Returns whether `symbol` is initialized from a table constructor.
    pub fn is_table(&self, symbol: SymbolId) -> bool {
        self.symbols
            .get(&symbol)
            .map(|info| info.is_table)
            .unwrap_or(false)
    }
}

struct EscapeAnalyzer<'m> {
    model: &'m SemanticModel,
    symbols: HashMap<SymbolId, SymbolEscape>,
    /// Local tables whose constructor has a key that can alias a string field.
    computed_table_keys: HashSet<SymbolId>,
    evaluator: Evaluator,
    /// Set when a write goes through the global environment table.
    environment_written: bool,
}

impl EscapeAnalyzer<'_> {
    fn entry(&mut self, symbol: SymbolId) -> &mut SymbolEscape {
        self.symbols.entry(symbol).or_default()
    }

    fn mark_escape(&mut self, symbol: SymbolId) {
        let entry = self.entry(symbol);
        entry.escapes = true;
        entry.hard_escapes += 1;
    }

    fn mark_local_copy(&mut self, symbol: SymbolId) {
        let entry = self.entry(symbol);
        entry.escapes = true;
        entry.local_copies += 1;
    }

    fn symbol(&self, identifier: &crate::nodes::Identifier) -> Option<SymbolId> {
        self.model.resolve_identifier(identifier)
    }

    fn analyze_block(&mut self, block: &Block) {
        for statement in block.iter_statements() {
            self.analyze_statement(statement);
        }
        if let Some(last_statement) = block.get_last_statement() {
            self.analyze_last_statement(last_statement);
        }
    }

    fn analyze_last_statement(&mut self, statement: &LastStatement) {
        if let LastStatement::Return(return_statement) = statement {
            for expression in return_statement.iter_expressions() {
                self.analyze_value(expression);
            }
        }
    }

    fn analyze_statement(&mut self, statement: &Statement) {
        match statement {
            Statement::Assign(assignment) => self.analyze_assign(assignment),
            Statement::Call(call) => self.analyze_call(call),
            Statement::CompoundAssign(assignment) => self.analyze_compound_assign(assignment),
            Statement::Do(do_statement) => self.analyze_block(do_statement.get_block()),
            Statement::Function(function) => {
                let target = function_name_variable(function.get_name());
                self.analyze_write_variable(&target);
                self.analyze_block(function.get_block());
            }
            Statement::GenericFor(generic_for) => {
                for expression in generic_for.iter_expressions() {
                    self.analyze_value(expression);
                }
                self.analyze_block(generic_for.get_block());
            }
            Statement::If(if_statement) => self.analyze_if_statement(if_statement),
            Statement::LocalAssign(assignment) => self.analyze_local_assign(assignment),
            Statement::LocalFunction(function) => self.analyze_block(function.get_block()),
            Statement::NumericFor(numeric_for) => self.analyze_numeric_for(numeric_for),
            Statement::Repeat(repeat) => {
                self.analyze_block(repeat.get_block());
                self.analyze_value(repeat.get_condition());
            }
            Statement::While(while_statement) => {
                self.analyze_value(while_statement.get_condition());
                self.analyze_block(while_statement.get_block());
            }
            Statement::TypeDeclaration(declaration) => self.analyze_type_declaration(declaration),
            Statement::TypeFunction(function) => self.analyze_block(function.get_block()),
            Statement::Goto(_) | Statement::Label(_) => {}
        }
    }

    fn analyze_if_statement(&mut self, if_statement: &IfStatement) {
        for branch in if_statement.iter_branches() {
            self.analyze_value(branch.get_condition());
            self.analyze_block(branch.get_block());
        }
        if let Some(else_block) = if_statement.get_else_block() {
            self.analyze_block(else_block);
        }
    }

    fn analyze_numeric_for(&mut self, numeric_for: &NumericForStatement) {
        self.analyze_value(numeric_for.get_start());
        self.analyze_value(numeric_for.get_end());
        if let Some(step) = numeric_for.get_step() {
            self.analyze_value(step);
        }
        self.analyze_block(numeric_for.get_block());
    }

    fn analyze_local_assign(&mut self, assignment: &VariableAssignment) {
        if assignment.variables_len() == assignment.values_len() {
            let variables: Vec<_> = assignment.iter_variables().collect();
            let values: Vec<_> = assignment.iter_values().collect();
            for (variable, value) in variables.iter().zip(values.iter()) {
                if let Expression::Table(table) = value {
                    if let Some(symbol) = self.symbol(variable.get_identifier()) {
                        self.entry(symbol).is_table = true;
                        if table_has_computed_key(table, &self.evaluator) {
                            self.computed_table_keys.insert(symbol);
                        }
                    }
                }
            }
        }

        for value in assignment.iter_values() {
            if let Expression::Identifier(identifier) = value {
                if let Some(symbol) = self.symbol(identifier) {
                    self.mark_local_copy(symbol);
                    continue;
                }
            }
            self.analyze_value(value);
        }
    }

    fn analyze_assign(&mut self, assignment: &AssignStatement) {
        for variable in assignment.iter_variables() {
            self.analyze_write_variable(variable);
        }

        for value in assignment.iter_values() {
            self.analyze_value(value);
        }
    }

    fn analyze_compound_assign(&mut self, assignment: &CompoundAssignStatement) {
        self.analyze_read_variable(assignment.get_variable());
        self.analyze_value(assignment.get_value());
    }

    /// Classifies a variable used as an assignment target.
    fn analyze_write_variable(&mut self, variable: &Variable) {
        match variable {
            Variable::Identifier(_) => {}
            Variable::Field(field) => {
                self.record_environment_write(field.get_prefix());
                self.record_field_access(field.get_prefix(), field.get_field(), true)
            }
            Variable::Index(index) => {
                self.record_environment_write(index.get_prefix());
                self.analyze_prefix_base(index.get_prefix());
                self.record_index_write(index);
                self.analyze_value(index.get_index());
            }
        }
    }

    /// Classifies a variable used both as a read and a write (`t.x += 1`).
    fn analyze_read_variable(&mut self, variable: &Variable) {
        match variable {
            Variable::Identifier(identifier) => {
                if let Some(symbol) = self.symbol(identifier) {
                    self.mark_escape(symbol);
                }
            }
            Variable::Field(field) => {
                self.record_environment_write(field.get_prefix());
                self.record_field_access(field.get_prefix(), field.get_field(), true)
            }
            Variable::Index(index) => {
                self.record_environment_write(index.get_prefix());
                self.analyze_prefix_base(index.get_prefix());
                self.record_index_read(index);
                self.record_index_write(index);
                self.analyze_value(index.get_index());
            }
        }
    }

    /// Records a write that goes through the global environment table.
    ///
    /// `_G.math.floor = custom`, and `local env = _G; env.math = custom`,
    /// replace a global's field without naming a standard-library base, so the
    /// write is attributed to the environment rather than to a specific global.
    fn record_environment_write(&mut self, prefix: &Prefix) {
        let Some(identifier) = root_identifier(prefix) else {
            return;
        };
        let Some(symbol) = self.symbol(identifier) else {
            return;
        };
        let Some(global) = self.model.try_immutable_alias_root(symbol) else {
            return;
        };
        let name = self.model.symbol(global).name.clone();
        if ENVIRONMENT_TABLE_NAMES.contains(&name.as_str()) {
            self.environment_written = true;
        }
    }

    fn record_field_access(&mut self, prefix: &Prefix, field: &Identifier, write: bool) {
        self.analyze_prefix_base(prefix);
        if let Some(identifier) = base_identifier(prefix) {
            if let Some(symbol) = self.symbol(identifier) {
                let name = field.get_name().clone();
                if write {
                    self.entry(symbol).field_writes.insert(name);
                } else {
                    self.entry(symbol).field_reads.insert(name);
                }
            }
        }
    }

    fn record_index_access(&mut self, index: &IndexExpression) {
        if let Some(identifier) = base_identifier(index.get_prefix()) {
            if let Some(symbol) = self.symbol(identifier) {
                match classify_table_key(&self.evaluator, index.get_index()) {
                    TableKeyKind::String(name) => {
                        self.entry(symbol).field_reads.insert(name);
                    }
                    TableKeyKind::Disjoint => {}
                    TableKeyKind::Dynamic => self.entry(symbol).has_dynamic_read = true,
                }
            }
        }
        self.analyze_value(index.get_index());
    }

    fn record_index_read(&mut self, index: &IndexExpression) {
        if let Some(identifier) = base_identifier(index.get_prefix()) {
            if let Some(symbol) = self.symbol(identifier) {
                match classify_table_key(&self.evaluator, index.get_index()) {
                    TableKeyKind::String(name) => {
                        self.entry(symbol).field_reads.insert(name);
                    }
                    TableKeyKind::Disjoint => {}
                    TableKeyKind::Dynamic => self.entry(symbol).has_dynamic_read = true,
                }
            }
        }
    }

    fn record_index_write(&mut self, index: &IndexExpression) {
        if let Some(identifier) = base_identifier(index.get_prefix()) {
            if let Some(symbol) = self.symbol(identifier) {
                match classify_table_key(&self.evaluator, index.get_index()) {
                    TableKeyKind::String(name) => {
                        self.entry(symbol).field_writes.insert(name);
                    }
                    TableKeyKind::Disjoint => {}
                    TableKeyKind::Dynamic => self.entry(symbol).has_dynamic_write = true,
                }
            }
        }
    }

    fn analyze_call(&mut self, call: &FunctionCall) {
        let prefix = call.get_prefix();
        if call.get_method().is_some() {
            self.mark_prefix_escaping(prefix);
        } else if let Some(symbol) = self.direct_identifier(prefix) {
            self.mark_escape(symbol);
        } else {
            self.analyze_prefix_base(prefix);
        }
        for parameter in call.get_method_type_instantiation() {
            self.analyze_type_parameter(parameter);
        }
        self.analyze_arguments(call.get_arguments());
    }

    fn mark_prefix_escaping(&mut self, prefix: &Prefix) {
        match prefix {
            Prefix::Identifier(identifier) => {
                if let Some(symbol) = self.symbol(identifier) {
                    self.mark_escape(symbol);
                }
            }
            Prefix::Field(field) => self.mark_prefix_escaping(field.get_prefix()),
            Prefix::Index(index) => {
                self.mark_prefix_escaping(index.get_prefix());
                self.analyze_value(index.get_index());
            }
            Prefix::Parenthese(parenthese) => {
                self.analyze_value(parenthese.inner_expression());
            }
            Prefix::Call(call) => self.analyze_call(call),
            Prefix::TypeInstantiation(instantiation) => {
                self.mark_prefix_escaping(instantiation.get_prefix());
                for parameter in instantiation.iter_types() {
                    self.analyze_type_parameter(parameter);
                }
            }
        }
    }

    fn direct_identifier(&self, prefix: &Prefix) -> Option<SymbolId> {
        match prefix {
            Prefix::Identifier(identifier) => self.symbol(identifier),
            Prefix::Parenthese(parenthese) => {
                self.direct_expression_identifier(parenthese.inner_expression())
            }
            _ => None,
        }
    }

    /// Looks through arbitrarily nested parentheses around an expression.
    fn direct_expression_identifier(&self, expression: &Expression) -> Option<SymbolId> {
        match expression {
            Expression::Identifier(identifier) => self.symbol(identifier),
            Expression::Parenthese(parenthese) => {
                self.direct_expression_identifier(parenthese.inner_expression())
            }
            _ => None,
        }
    }

    fn analyze_arguments(&mut self, arguments: &Arguments) {
        match arguments {
            Arguments::Tuple(tuple) => {
                for value in tuple.iter_values() {
                    self.analyze_value(value);
                }
            }
            Arguments::String(_) => {}
            Arguments::Table(table) => self.analyze_table(table),
        }
    }

    /// Analyzes a prefix used as the base of a field or index access.
    fn analyze_prefix_base(&mut self, prefix: &Prefix) {
        match prefix {
            Prefix::Identifier(_) => {}
            Prefix::Field(field) => {
                self.record_field_access(field.get_prefix(), field.get_field(), false)
            }
            Prefix::Index(index) => {
                self.analyze_prefix_base(index.get_prefix());
                self.record_index_access(index)
            }
            Prefix::Parenthese(parenthese) => {
                self.analyze_base(parenthese.inner_expression());
            }
            Prefix::Call(call) => self.analyze_call(call),
            Prefix::TypeInstantiation(instantiation) => {
                self.mark_prefix_escaping(instantiation.get_prefix());
                for parameter in instantiation.iter_types() {
                    self.analyze_type_parameter(parameter);
                }
            }
        }
    }

    /// Analyzes an expression used as the base of a field or index access.
    fn analyze_base(&mut self, expression: &Expression) {
        match expression {
            Expression::Identifier(_) => {}
            Expression::Field(field) => {
                self.record_field_access(field.get_prefix(), field.get_field(), false)
            }
            Expression::Index(index) => {
                self.analyze_prefix_base(index.get_prefix());
                self.record_index_access(index)
            }
            Expression::Parenthese(parenthese) => self.analyze_base(parenthese.inner_expression()),
            Expression::Call(call) => self.analyze_call(call),
            other => self.analyze_value(other),
        }
    }

    /// Analyzes an expression whose value is consumed.
    fn analyze_value(&mut self, expression: &Expression) {
        match expression {
            Expression::Binary(binary) => {
                self.analyze_value(binary.left());
                self.analyze_value(binary.right());
            }
            Expression::Call(call) => self.analyze_call(call),
            Expression::Field(field) => {
                self.record_field_access(field.get_prefix(), field.get_field(), false)
            }
            Expression::Function(function) => self.analyze_block(function.get_block()),
            Expression::Identifier(identifier) => {
                if let Some(symbol) = self.symbol(identifier) {
                    self.mark_escape(symbol);
                }
            }
            Expression::If(if_expression) => self.analyze_if_expression(if_expression),
            Expression::Index(index) => {
                self.analyze_prefix_base(index.get_prefix());
                self.record_index_access(index);
            }
            Expression::InterpolatedString(string) => self.analyze_interpolated_string(string),
            Expression::Parenthese(parenthese) => self.analyze_value(parenthese.inner_expression()),
            Expression::Table(table) => self.analyze_table(table),
            Expression::Unary(unary) => self.analyze_unary(unary),
            Expression::TypeCast(type_cast) => self.analyze_value(type_cast.get_expression()),
            Expression::TypeInstantiation(instantiation) => {
                self.mark_prefix_escaping(instantiation.get_prefix());
                for parameter in instantiation.iter_types() {
                    self.analyze_type_parameter(parameter);
                }
            }
            Expression::False(_)
            | Expression::Nil(_)
            | Expression::Number(_)
            | Expression::String(_)
            | Expression::True(_)
            | Expression::VariableArguments(_) => {}
        }
    }

    fn analyze_if_expression(&mut self, if_expression: &IfExpression) {
        self.analyze_value(if_expression.get_condition());
        self.analyze_value(if_expression.get_result());
        for branch in if_expression.iter_branches() {
            self.analyze_value(branch.get_condition());
            self.analyze_value(branch.get_result());
        }
        self.analyze_value(if_expression.get_else_result());
    }

    fn analyze_unary(&mut self, unary: &UnaryExpression) {
        self.analyze_value(unary.get_expression());
    }

    fn analyze_interpolated_string(&mut self, string: &InterpolatedStringExpression) {
        for segment in string.iter_segments() {
            if let crate::nodes::InterpolationSegment::Value(value) = segment {
                self.analyze_value(value.get_expression());
            }
        }
    }

    fn analyze_table(&mut self, table: &TableExpression) {
        for entry in table.iter_entries() {
            match entry {
                TableEntry::Field(field) => self.analyze_value(field.get_value()),
                TableEntry::Index(index) => {
                    self.analyze_value(index.get_key());
                    self.analyze_value(index.get_value());
                }
                TableEntry::Value(value) => self.analyze_value(value),
            }
        }
    }

    fn analyze_type_declaration(&mut self, declaration: &TypeDeclarationStatement) {
        self.analyze_type(declaration.get_type());
    }

    fn analyze_type(&mut self, r#type: &Type) {
        let mut r#type = r#type.clone();
        let mut processor = TypeExpressionProcessor { analyzer: self };
        DefaultVisitor::visit_type(&mut r#type, &mut processor);
    }

    fn analyze_type_parameter(&mut self, parameter: &TypeParameter) {
        match parameter {
            TypeParameter::Type(r#type) => self.analyze_type(r#type),
            TypeParameter::TypePack(type_pack) => {
                for r#type in type_pack.iter() {
                    self.analyze_type(r#type);
                }
                match type_pack.get_variadic_type() {
                    Some(VariadicArgumentType::VariadicTypePack(pack)) => {
                        self.analyze_type(pack.get_type());
                    }
                    Some(VariadicArgumentType::GenericTypePack(_)) | None => {}
                }
            }
            TypeParameter::VariadicTypePack(variadic) => self.analyze_type(variadic.get_type()),
            TypeParameter::GenericTypePack(_) => {}
        }
    }
}

struct TypeExpressionProcessor<'a, 'm> {
    analyzer: &'a mut EscapeAnalyzer<'m>,
}

impl NodeProcessor for TypeExpressionProcessor<'_, '_> {
    fn process_expression_type(&mut self, expression_type: &mut ExpressionType) {
        self.analyzer
            .analyze_value(expression_type.get_expression());
    }
}

/// Returns the identifier at the root of a prefix chain (`a.b.c` yields `a`).
///
/// A call or a computed base has no static root, so it yields `None`.
fn root_identifier(prefix: &Prefix) -> Option<&Identifier> {
    match prefix {
        Prefix::Identifier(identifier) => Some(identifier),
        Prefix::Field(field) => root_identifier(field.get_prefix()),
        Prefix::Index(index) => root_identifier(index.get_prefix()),
        Prefix::TypeInstantiation(instantiation) => root_identifier(instantiation.get_prefix()),
        Prefix::Parenthese(parenthese) => {
            root_identifier_of_expression(parenthese.inner_expression())
        }
        Prefix::Call(_) => None,
    }
}

/// Returns the identifier at the root of an expression used as a base.
fn root_identifier_of_expression(expression: &Expression) -> Option<&Identifier> {
    match expression {
        Expression::Identifier(identifier) => Some(identifier),
        Expression::Field(field) => root_identifier(field.get_prefix()),
        Expression::Index(index) => root_identifier(index.get_prefix()),
        Expression::TypeInstantiation(instantiation) => root_identifier(instantiation.get_prefix()),
        Expression::Parenthese(parenthese) => {
            root_identifier_of_expression(parenthese.inner_expression())
        }
        _ => None,
    }
}

/// Returns the identifier at the root of a field or index base, looking through
/// parentheses and type instantiations.
///
/// A parenthesized base such as `(table).field` still reads or writes a field of
/// `table`, so it must be recorded like the unparenthesized form.
fn base_identifier(prefix: &Prefix) -> Option<&Identifier> {
    match prefix {
        Prefix::Identifier(identifier) => Some(identifier),
        Prefix::Parenthese(parenthese) => base_expression_identifier(parenthese.inner_expression()),
        Prefix::TypeInstantiation(instantiation) => base_identifier(instantiation.get_prefix()),
        Prefix::Field(_) | Prefix::Index(_) | Prefix::Call(_) => None,
    }
}

/// Looks through arbitrarily nested parentheses in a field or index base.
fn base_expression_identifier(expression: &Expression) -> Option<&Identifier> {
    match expression {
        Expression::Identifier(identifier) => Some(identifier),
        Expression::Parenthese(parenthese) => {
            base_expression_identifier(parenthese.inner_expression())
        }
        _ => None,
    }
}

/// Returns whether any index entry in a table constructor has a key that can
/// alias a string field.
fn table_has_computed_key(table: &TableExpression, evaluator: &Evaluator) -> bool {
    table.iter_entries().any(|entry| {
        matches!(
            entry,
            TableEntry::Index(index)
                if matches!(
                    classify_table_key(evaluator, index.get_key()),
                    TableKeyKind::Dynamic
                )
        )
    })
}

/// The field-key space a table index expression can reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TableKeyKind {
    /// A static UTF-8 string key, equivalent to a `.field` access.
    String(String),
    /// A statically known non-string primitive key. Lua keeps string and
    /// non-string keys in disjoint namespaces.
    Disjoint,
    /// A key that may alias any string field, or whose evaluation is not a
    /// provably pure non-nil primitive.
    Dynamic,
}

/// Classifies a table constructor or index key using the dialect's evaluator.
///
/// Only pure expressions with no identifier environment are folded. Strings are
/// static field names; numbers, integers and booleans cannot alias string keys;
/// everything else stays conservatively dynamic.
pub(crate) fn classify_table_key(evaluator: &Evaluator, expression: &Expression) -> TableKeyKind {
    if !evaluator.is_pure(expression) {
        return TableKeyKind::Dynamic;
    }
    let Some(value) = evaluator.evaluate_with(expression, &|_| None) else {
        return TableKeyKind::Dynamic;
    };
    match value {
        LuaValue::String(value) => match String::from_utf8(value) {
            Ok(value) => TableKeyKind::String(value),
            // Valid Lua fields are UTF-8 in this AST. A non-UTF-8 byte string
            // cannot equal any string field we can rename.
            Err(_) => TableKeyKind::Disjoint,
        },
        LuaValue::Number(_) | LuaValue::Integer(_) | LuaValue::True | LuaValue::False => {
            TableKeyKind::Disjoint
        }
        LuaValue::Function | LuaValue::Nil | LuaValue::Table | LuaValue::Unknown => {
            TableKeyKind::Dynamic
        }
    }
}

/// Collects the globals whose table an occurrence can mutate.
///
/// A global is exposed when it, or an immutable alias of it, has a field
/// written, is written through a dynamic index, or escapes as a value.
fn collect_exposed_globals(
    symbols: &HashMap<SymbolId, SymbolEscape>,
    model: &SemanticModel,
) -> HashSet<SymbolId> {
    let mut exposed = HashSet::new();
    for (symbol, info) in symbols {
        let mutates =
            info.hard_escapes > 0 || !info.field_writes.is_empty() || info.has_dynamic_write;
        if !mutates {
            continue;
        }
        let Some(root) = model.try_immutable_alias_root(*symbol) else {
            continue;
        };
        if model
            .try_symbol(root)
            .is_some_and(|symbol| symbol.kind == SymbolKind::Global)
        {
            exposed.insert(root);
        }
    }

    exposed
}

/// Returns whether the block itself can replace a global through a route it
/// cannot attribute to a specific name.
///
/// That is: a write that reaches a field of the environment table (`_G` or
/// `_ENV`), a reassignment of `_ENV`, source loaded and executed at runtime
/// (`load`, `loadstring`, `dofile`, `loadfile`), an environment change
/// (`setfenv`, `getfenv`), or an upvalue swap through `debug`
/// (`debug.setupvalue`, `debug.setfenv`). Each of those can replace a global the
/// block leaves alone, so every global becomes unreliable.
///
/// Loaded modules (`require`) are deliberately not one of them: a module is a
/// separate unit that only the whole-program build can see, and treating its
/// presence as "the world changed" would refuse every modular program instead
/// of reasoning about the one being transformed.
fn global_environment_is_open(
    symbols: &HashMap<SymbolId, SymbolEscape>,
    model: &SemanticModel,
    environment_written: bool,
) -> bool {
    if environment_written {
        return true;
    }
    if GLOBAL_ENVIRONMENT_NAMES
        .iter()
        .any(|name| model.global_symbol(name).is_some())
    {
        return true;
    }
    // A lexical `_ENV` shadows the default environment for every global access
    // in its scope, including accesses in nested closures. Its declaration is
    // enough to make the environment open; its initializer need not be opaque.
    if model
        .symbols
        .iter()
        .any(|symbol| symbol.kind != SymbolKind::Global && symbol.name == ENVIRONMENT_NAME)
    {
        return true;
    }
    // Reassigning a global `_ENV` changes the table every global name resolves
    // to.
    if model
        .global_symbol(ENVIRONMENT_NAME)
        .is_some_and(|global| model.symbol(global).write_count != 0)
    {
        return true;
    }

    let Some(debug) = model.global_symbol(DEBUG_LIBRARY_NAME) else {
        return false;
    };
    symbols.iter().any(|(symbol, info)| {
        model.try_immutable_alias_root(*symbol) == Some(debug)
            && REFLECTION_FIELD_NAMES
                .iter()
                .any(|name| info.field_reads.contains(*name))
    })
}

/// Names that run code the analysis cannot see, so any global can be replaced
/// through them.
///
/// `require` is deliberately absent: it loads a separate unit, which only the
/// whole-program build can see. Treating it as "the world changed" would refuse
/// every modular program, which is not a correctness argument.
const GLOBAL_ENVIRONMENT_NAMES: [&str; 6] = [
    "load",
    "loadstring",
    "dofile",
    "loadfile",
    "setfenv",
    "getfenv",
];

/// The name that binds the environment in Lua 5.2 and later.
const ENVIRONMENT_NAME: &str = "_ENV";

/// The names that refer to the global environment table.
const ENVIRONMENT_TABLE_NAMES: [&str; 2] = ["_G", ENVIRONMENT_NAME];

/// `debug` functions that replace an upvalue or an environment.
const REFLECTION_FIELD_NAMES: [&str; 2] = ["setupvalue", "setfenv"];

/// The standard library whose fields can swap a function's environment.
const DEBUG_LIBRARY_NAME: &str = "debug";

/// Builds the assignment target represented by a function statement name.
///
/// `function math.floor()` writes `math.floor`, `function t:m()` writes
/// `t.m`, and a bare `function f()` writes `f`; analyzing that target with the
/// normal assignment rules keeps escape facts consistent with `math.floor =
/// function() end`.
fn function_name_variable(name: &FunctionName) -> Variable {
    let base = name.get_name().clone();
    let mut fields = name.get_field_names().iter().cloned();
    let method = name.get_method().cloned();

    let Some(first_field) = fields.next() else {
        return match method {
            Some(method) => Variable::from(FieldExpression::new(base, method)),
            None => Variable::from(base),
        };
    };

    let mut field = FieldExpression::new(base, first_field);
    for next in fields {
        field = FieldExpression::new(field, next);
    }
    if let Some(method) = method {
        field = FieldExpression::new(field, method);
    }
    Variable::from(field)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Parser;

    /// Returns the names of the globals the program can mutate.
    fn exposed(code: &str) -> HashSet<String> {
        let (block, model) = Parser::default()
            .parse_analyzed(code)
            .unwrap_or_else(|error| panic!("`{code}` must analyze: {error}"));
        EscapeAnalysis::analyze(&block, &model)
            .exposed_globals()
            .iter()
            .map(|symbol| model.symbol(*symbol).name.clone())
            .collect()
    }

    #[test]
    fn a_field_write_exposes_its_global() {
        for code in [
            "math.floor = function() end",
            "math['floor'] = function() end",
            "math[key] = function() end",
            // A parenthesized base still writes a field of `math`.
            "(math).floor = function() end",
            "(math)[key] = function() end",
            // A function statement is the same write in declaration form.
            "function math.floor() end",
            "function string.format() end",
            "function math:method() end",
        ] {
            assert!(
                exposed(code).contains("math") || exposed(code).contains("string"),
                "`{code}`"
            );
        }
    }

    #[test]
    fn a_function_statement_target_records_field_writes() {
        let (block, model) = Parser::default()
            .parse_analyzed("local t = {}\nfunction t.dead() end")
            .expect("the program must analyze");
        let analysis = EscapeAnalysis::analyze(&block, &model);
        let symbol = model
            .symbols
            .iter()
            .find(|symbol| symbol.name == "t")
            .expect("the local table must be modeled")
            .id;

        assert!(
            analysis
                .info(symbol)
                .is_some_and(|info| info.field_writes.contains("dead")),
            "the function target field was not recorded"
        );
    }

    #[test]
    fn nested_parentheses_do_not_hide_field_or_dynamic_accesses() {
        let (block, model) = Parser::default()
            .parse_analyzed("local t = {}\nreturn ((t)).x")
            .expect("the program must analyze");
        let analysis = EscapeAnalysis::analyze(&block, &model);
        let t = model
            .symbols
            .iter()
            .find(|symbol| symbol.name == "t")
            .expect("the local table must be modeled")
            .id;
        assert!(!analysis.escapes(t));
        assert!(analysis.is_field_read(t, "x"));

        let (block, model) = Parser::default()
            .parse_analyzed("local t = {}\n(((t))).x = 1\nreturn 0")
            .expect("the program must analyze");
        let analysis = EscapeAnalysis::analyze(&block, &model);
        let t = model
            .symbols
            .iter()
            .find(|symbol| symbol.name == "t")
            .expect("the local table must be modeled")
            .id;
        assert!(
            analysis
                .info(t)
                .is_some_and(|info| info.field_writes.contains("x")),
            "a nested parenthesized write is still a field write"
        );
        assert!(analysis.is_confined_table(&model, t));

        let (block, model) = Parser::default()
            .parse_analyzed("(((_G))).custom = 1")
            .expect("the program must analyze");
        let analysis = EscapeAnalysis::analyze(&block, &model);
        assert!(
            analysis.global_environment_is_open(),
            "nested parentheses must not hide an environment write"
        );

        for code in [
            "local t = {}\nreturn (((t)))[key]",
            "local t = {}\n(((t)))[key] = 1\nreturn 0",
        ] {
            let (block, model) = Parser::default()
                .parse_analyzed(code)
                .unwrap_or_else(|error| panic!("`{code}` must analyze: {error}"));
            let analysis = EscapeAnalysis::analyze(&block, &model);
            let t = model
                .symbols
                .iter()
                .find(|symbol| symbol.name == "t")
                .expect("the local table must be modeled")
                .id;
            assert!(
                analysis.has_dynamic_read(t) || analysis.has_dynamic_write(t),
                "`{code}` must retain its dynamic access"
            );
        }

        let (block, model) = Parser::default()
            .parse_analyzed("local t = {}\n((t))()")
            .expect("the program must analyze");
        let analysis = EscapeAnalysis::analyze(&block, &model);
        let t = model
            .symbols
            .iter()
            .find(|symbol| symbol.name == "t")
            .expect("the local table must be modeled")
            .id;
        assert!(
            analysis.escapes(t),
            "a doubly-parenthesized call target still escapes"
        );
    }

    #[test]
    fn computed_constructor_keys_prevent_confinement() {
        for code in [
            "local t = { [key] = 1 }\nreturn 0",
            "local t = { [nil] = 1 }\nreturn 0",
            "local t = { [f()] = 1 }\nreturn 0",
            "local t = { [key] = 1, health = 2 }\nreturn t.health",
        ] {
            let (block, model) = Parser::default()
                .parse_analyzed(code)
                .unwrap_or_else(|error| panic!("`{code}` must analyze: {error}"));
            let analysis = EscapeAnalysis::analyze(&block, &model);
            let t = model
                .symbols
                .iter()
                .find(|symbol| symbol.name == "t")
                .expect("the local table must be modeled")
                .id;
            assert!(
                analysis.has_computed_constructor_key(t),
                "`{code}` must report a computed constructor key"
            );
            assert!(
                !analysis.is_confined_table(&model, t),
                "`{code}` must not be confined"
            );
        }

        for code in [
            "local t = { ['health'] = 1, 'keep' }\nreturn t.health",
            "local t = { [1] = 1 }\nreturn 0",
            "local t = { [-1] = 1 }\nreturn 0",
            "local t = { [1 + 1] = 1 }\nreturn 0",
            "local t = { [true] = 1 }\nreturn 0",
            "local t = { [false] = 1 }\nreturn 0",
            "local t = { ['hea' .. 'lth'] = 1 }\nreturn t.health",
        ] {
            let (block, model) = Parser::default()
                .parse_analyzed(code)
                .unwrap_or_else(|error| panic!("`{code}` must analyze: {error}"));
            let analysis = EscapeAnalysis::analyze(&block, &model);
            let t = model
                .symbols
                .iter()
                .find(|symbol| symbol.name == "t")
                .expect("the local table must be modeled")
                .id;
            assert!(
                !analysis.has_computed_constructor_key(t),
                "`{code}` has a disjoint or static constructor key"
            );
            assert!(
                analysis.is_confined_table(&model, t),
                "`{code}` must stay confined"
            );
        }
    }

    #[test]
    fn an_alias_write_exposes_the_global_it_aliases() {
        for code in [
            "local m = math\nm.floor = function() end",
            "local m = math\nlocal n = m\nn.floor = function() end",
            "local m = math\nm[key] = function() end",
        ] {
            assert!(exposed(code).contains("math"), "`{code}`");
        }
    }

    #[test]
    fn escaping_a_table_exposes_its_global() {
        for code in [
            "install(math)",
            "local m = math\ninstall(m)",
            "local t = { math }",
            "return math",
            "math:method()",
        ] {
            assert!(exposed(code).contains("math"), "`{code}`");
        }
    }

    #[test]
    fn reading_a_table_field_does_not_expose_it() {
        for code in [
            "local x = math.floor(1.5)\nreturn x",
            "local m = math\nreturn m.floor(1.5)",
            "return math.floor",
            "return math['floor']",
            "math.floor(1.5)",
        ] {
            assert!(!exposed(code).contains("math"), "`{code}`");
        }
    }

    #[test]
    fn a_nested_field_write_does_not_expose_the_root() {
        // Writing `math.helpers.floor` leaves `math.floor` untouched.
        assert!(!exposed("math.helpers.floor = 1").contains("math"));
    }

    /// Returns whether the program can reach the global environment.
    fn environment_open(code: &str) -> bool {
        let (block, model) = Parser::default()
            .parse_analyzed(code)
            .unwrap_or_else(|error| panic!("`{code}` must analyze: {error}"));
        EscapeAnalysis::analyze(&block, &model).global_environment_is_open()
    }

    #[test]
    fn the_global_environment_is_open_through_writes_and_opaque_code() {
        for code in [
            "_G.math.floor = function() end",
            "_ENV.math.floor = function() end",
            "function _G.foo() end",
            "function _ENV.foo() end",
            "_G[key] = 1",
            "local env = _G\nenv.math.floor = function() end",
            "(math).floor = 1\n_G[key] = 1",
            "_ENV = {}",
            "local _ENV = {}",
            "local _ENV = _ENV",
            "local function f(_ENV) return _ENV end",
            "setfenv(1, {})",
            "getfenv(1)",
            "load('return 1')",
            "loadstring('return 1')",
            "dofile('script.lua')",
            "loadfile('script.lua')",
            "debug.setupvalue(f, 1, {})",
            "debug.setfenv(f, {})",
            "local d = debug\nd.setupvalue(f, 1, {})",
        ] {
            assert!(environment_open(code), "`{code}`");
        }
    }

    #[test]
    fn the_global_environment_is_closed_otherwise() {
        for code in [
            "return math.floor(1.5)",
            "debug.profilebegin('x')",
            "debug.traceback('x')",
            "local d = debug\nreturn d.profilebegin",
            "assert(x)",
            "print('hello')",
            // Loading a module, and reading the environment, replace nothing.
            "require('./module')",
            "local env = _ENV or _G\nreturn env",
            // Writing a *named* global is attributed to that global, not to the
            // environment as a whole.
            "math.floor = function() end",
            "local math = math\nreturn math.floor(1.5)",
        ] {
            assert!(!environment_open(code), "`{code}`");
        }
    }
}
