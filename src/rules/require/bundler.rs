//! Identity-based module bundling.
//!
//! The bundler is a pure consumer of the two layers below it. Dependency
//! discovery, path resolution and topological ordering come from
//! [`crate::modules::ModuleResolver`]; the module boundaries, export
//! interfaces and import bindings come from
//! [`crate::semantic::MultiModuleModel`]. This module never resolves a
//! cross-module name by string dictionary: references are retargeted through
//! the target module's interface by identity, and a reference that cannot be
//! resolved that way is a typed error.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::mem;

use crate::modules::{ModuleProvider, ModuleResolver, ResolveError, ResolvedModules};
use crate::nodes::{
    AssignStatement, Block, Expression, FunctionAssignment, FunctionCall, FunctionExpression,
    Identifier, IfStatement, IndexExpression, Prefix, ReturnStatement, Statement, StringExpression,
    Type, TypeField, TypeName, TypedIdentifier, Variable, VariableAssignment,
};
use crate::parser::ParserError;
use crate::process::{DefaultVisitor, NodeProcessor, NodeVisitor};
use crate::rules::NameGenerator;
use crate::semantic::{
    is_builtin_type_name, ModuleError, ModuleId, MultiModuleModel, SemanticError, SymbolKind,
    TypeId,
};

use super::convert::{convert_require, RequirePathConverter};
use super::link;

/// The key used for the entry chunk in the resolved module graph.
const ROOT_KEY: &str = "<root>";

/// An error produced while bundling modules.
#[derive(Debug)]
pub enum BundleError {
    /// A required module is not provided.
    MissingModule {
        /// The normalized path that could not be loaded.
        path: String,
    },
    /// Modules require each other cyclically.
    CyclicRequire {
        /// The module that closes the cycle.
        path: String,
    },
    /// A module source could not be parsed.
    Parse {
        /// The module path.
        path: String,
        /// The parser error.
        error: ParserError,
    },
    /// A module source could not be analyzed.
    Analysis {
        /// The module path.
        path: String,
        /// The semantic error.
        error: SemanticError,
    },
    /// A resolved `require` call does not use a static string argument.
    NonLiteralRequire {
        /// The module containing the call, or `None` for the root chunk.
        module: Option<String>,
        /// The source line of the call, if known.
        line: Option<usize>,
    },
    /// Two modules export types with the same name.
    DuplicateExportedType {
        /// The conflicting type name.
        name: String,
    },
    /// A referenced type is exported by a module that the caller does not
    /// import.
    UnimportedType {
        /// The referring module key.
        module: String,
        /// The type name.
        name: String,
    },
    /// A provider found a module but could not read its source.
    ModuleLoad {
        /// The load error.
        error: crate::modules::ModuleLoadError,
    },
    /// A cross-module reference could not be resolved by identity.
    Module(ModuleError),
    /// An exported type would escape module scope while containing a
    /// `typeof(...)` expression that depends on a module-local symbol.
    TypeExpressionCapturesLocal {
        /// The module key.
        module: String,
        /// The exported type name.
        name: String,
    },
}

impl From<ResolveError> for BundleError {
    fn from(error: ResolveError) -> Self {
        match error {
            ResolveError::MissingModule { path } => BundleError::MissingModule { path },
            ResolveError::ModuleLoad { error } => BundleError::ModuleLoad { error },
            ResolveError::CyclicRequire { path } => BundleError::CyclicRequire { path },
            ResolveError::Parse { path, error } => BundleError::Parse { path, error },
            ResolveError::Analysis { path, error } => BundleError::Analysis { path, error },
            ResolveError::NonLiteralRequire { module, line } => {
                let module = (module != ROOT_KEY).then_some(module);
                BundleError::NonLiteralRequire { module, line }
            }
            ResolveError::Interface(error) => BundleError::Module(error),
        }
    }
}

impl fmt::Display for BundleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BundleError::MissingModule { path } => write!(f, "module `{}` was not found", path),
            BundleError::ModuleLoad { error } => write!(f, "{}", error),
            BundleError::CyclicRequire { path } => {
                write!(f, "cyclic require involving module `{}`", path)
            }
            BundleError::Parse { path, error } => {
                write!(f, "failed to parse module `{}`: {}", path, error)
            }
            BundleError::Analysis { path, error } => {
                write!(f, "failed to analyze module `{}`: {}", path, error)
            }
            BundleError::NonLiteralRequire { module, line } => {
                if let Some(module) = module {
                    write!(f, "module `{}` requires a non-literal path", module)?;
                } else {
                    write!(f, "the chunk requires a non-literal path")?;
                }
                if let Some(line) = line {
                    write!(f, " at line {}", line)?;
                }
                Ok(())
            }
            BundleError::DuplicateExportedType { name } => write!(
                f,
                "exported type `{}` is declared by more than one module",
                name
            ),
            BundleError::UnimportedType { module, name } => write!(
                f,
                "module `{}` references the type `{}`, which it does not import",
                module, name
            ),
            BundleError::Module(error) => write!(f, "{}", error),
            BundleError::TypeExpressionCapturesLocal { module, name } => write!(
                f,
                "exported type `{}` in module `{}` captures a module-local value in typeof(...)",
                name, module
            ),
        }
    }
}

impl std::error::Error for BundleError {}

/// Bundles every statically resolvable module reachable from `block`.
///
/// Discovery, path resolution and cycle detection are handled by the module
/// resolver; cross-module references are retargeted through each module's
/// declared interface. Returns the number of modules bundled and writes the
/// resulting chunk back into `block`.
pub fn bundle_modules<P: ModuleProvider>(
    block: &mut Block,
    model: &crate::semantic::SemanticModel,
    provider: &P,
) -> Result<usize, BundleError> {
    bundle_modules_with_config(
        block,
        model,
        provider,
        crate::Parser::default(),
        crate::semantic::SemanticOptions::default(),
    )
}

/// Like [`bundle_modules`], parsing modules with `parser` and analyzing them
/// with `options`.
///
/// Use this to bundle a Lua 5.2/5.3 graph or to analyze modules strictly, so a
/// module that fails analysis is a typed [`BundleError::Analysis`] instead of a
/// silent success.
pub fn bundle_modules_with_config<P: ModuleProvider>(
    block: &mut Block,
    model: &crate::semantic::SemanticModel,
    provider: &P,
    parser: crate::Parser,
    options: crate::semantic::SemanticOptions,
) -> Result<usize, BundleError> {
    // Resolve from a clone so a failed resolve leaves the caller's block
    // untouched; the original is only replaced once bundling succeeds.
    let root_block = block.clone();
    let resolved = ModuleResolver::new(provider)
        .with_parser(parser)
        .with_semantic_options(options)
        .resolve(root_block, model.clone(), ROOT_KEY)
        .map_err(BundleError::from)?;

    let module_count = resolved
        .order
        .iter()
        .filter(|module| **module != resolved.root)
        .count();

    if module_count == 0 {
        let mut resolved = resolved;
        let root = resolved.root;
        *block = mem::take(&mut resolved.graph.module_mut(root).block);
        return Ok(0);
    }

    *block = bundle_graph(resolved)?;
    Ok(module_count)
}

fn bundle_graph(resolved: ResolvedModules) -> Result<Block, BundleError> {
    let ResolvedModules {
        mut graph,
        root,
        order,
    } = resolved;

    let mut names = NameGenerator::new(&graph.module(root).model);
    for module in graph.iter_ids() {
        let module = graph.module(module);
        for symbol in &module.model.symbols {
            names.reserve(symbol.name.clone());
        }
        for type_symbol in &module.model.types {
            names.reserve(type_symbol.name.clone());
        }
    }

    validate_cross_module_types(&graph, &order, root)?;
    let linked_values = link::link_exported_values(&mut graph, root, &order, &mut names);
    let hoisted_types = hoist_exported_types(&mut graph, root, &order, &mut names)?;

    let modules_name = names
        .generate_with_prefix("__R4_MODULES")
        .expect("the reserved prefix is a valid identifier");
    let cache_name = names
        .generate_with_prefix("__R4_CACHE")
        .expect("the reserved prefix is a valid identifier");
    let loaded_name = names
        .generate_with_prefix("__R4_LOADED")
        .expect("the reserved prefix is a valid identifier");
    let load_name = names
        .generate_with_prefix("__R4_LOAD")
        .expect("the reserved prefix is a valid identifier");
    let key_name = names
        .generate_with_prefix("__R4_KEY")
        .expect("the reserved prefix is a valid identifier");
    let result_name = names
        .generate_with_prefix("__R4_RESULT")
        .expect("the reserved prefix is a valid identifier");

    let mut definitions = vec![build_loader(
        &modules_name,
        &cache_name,
        &loaded_name,
        &load_name,
        &key_name,
        &result_name,
    )];

    for module_id in order.iter().copied().filter(|module| *module != root) {
        let path = graph.module(module_id).key.clone();
        let converter = LoaderConverter {
            load: load_name.clone(),
            base_directory: crate::modules::parent_directory(&path),
            module_key: path.clone(),
        };
        {
            let module = graph.module_mut(module_id);
            convert_require(&mut module.block, &module.model, &converter)
                .expect("resolved modules contain no non-literal requires");
        }
        let block = mem::take(&mut graph.module_mut(module_id).block);
        definitions.push(build_module_definition(&modules_name, &path, block));
    }

    {
        let converter = LoaderConverter {
            load: load_name,
            base_directory: String::new(),
            module_key: ROOT_KEY.to_owned(),
        };
        let module = graph.module_mut(root);
        convert_require(&mut module.block, &module.model, &converter)
            .expect("resolved modules contain no non-literal requires");
    }

    let mut root_block = mem::take(&mut graph.module_mut(root).block);
    let mut statements = linked_values;
    statements.extend(hoisted_types);
    statements.extend(definitions);
    statements.extend(root_block.take_statements());
    root_block.set_statements(statements);

    Ok(root_block)
}

// ----------------------------------------------------------------------
// Cross-module type validation and hoisting
// ----------------------------------------------------------------------

struct TypeValidator<'a> {
    graph: &'a MultiModuleModel,
    module: ModuleId,
    error: Option<BundleError>,
    skip_field_type_name: bool,
}

impl NodeProcessor for TypeValidator<'_> {
    fn process_type_field(&mut self, type_field: &mut TypeField) {
        if self.error.is_some() {
            return;
        }

        let module = self.graph.module(self.module);
        let namespace = type_field.get_namespace();
        let Some(alias) = module.model.resolve_identifier(namespace) else {
            self.error = Some(BundleError::Module(ModuleError::UnknownImportAlias {
                module: module.key.clone(),
                name: namespace.get_name().clone(),
            }));
            return;
        };
        let Some(target) = self.graph.import_target(self.module, alias) else {
            self.error = Some(BundleError::Module(ModuleError::UnknownImportAlias {
                module: module.key.clone(),
                name: namespace.get_name().clone(),
            }));
            return;
        };
        let name = type_field.get_type_name().get_type_name().get_name();
        if !self.graph.module(target).interface.types.contains_key(name) {
            self.error = Some(BundleError::Module(ModuleError::UnknownExport {
                module: self.graph.module(target).key.clone(),
                name: name.clone(),
            }));
            return;
        }

        // The field name is qualified by an imported namespace, not an
        // unqualified type name. Its own type parameters are still visited.
        self.skip_field_type_name = true;
    }

    fn process_type_name(&mut self, type_name: &mut TypeName) {
        if self.skip_field_type_name {
            self.skip_field_type_name = false;
            return;
        }
        if self.error.is_some() {
            return;
        }

        let identifier = type_name.get_type_name();
        if self
            .graph
            .module(self.module)
            .model
            .resolve_type(identifier)
            .is_some()
        {
            return;
        }

        let name = identifier.get_name();
        if is_builtin_type_name(name) {
            return;
        }

        match self.graph.resolve_imported_type(self.module, name) {
            Ok(_) => {}
            Err(ModuleError::UnknownImportedType { .. }) => {
                if !self.graph.modules_exporting_type(name).is_empty() {
                    self.error = Some(BundleError::UnimportedType {
                        module: self.graph.module(self.module).key.clone(),
                        name: name.clone(),
                    });
                }
            }
            Err(error) => self.error = Some(BundleError::Module(error)),
        }
    }
}

fn validate_cross_module_types(
    graph: &MultiModuleModel,
    order: &[ModuleId],
    root: ModuleId,
) -> Result<(), BundleError> {
    let mut modules: Vec<ModuleId> = order.to_vec();
    if !modules.contains(&root) {
        modules.push(root);
    }

    for module in modules {
        let mut block = graph.module(module).block.clone();
        let mut validator = TypeValidator {
            graph,
            module,
            error: None,
            skip_field_type_name: false,
        };
        DefaultVisitor::visit_block(&mut block, &mut validator);
        if let Some(error) = validator.error {
            return Err(error);
        }
    }

    Ok(())
}

struct TypeRenamer<'a> {
    graph: &'a MultiModuleModel,
    module: ModuleId,
    local: &'a HashMap<TypeId, String>,
    global: &'a HashMap<(ModuleId, TypeId), String>,
}

impl NodeProcessor for TypeRenamer<'_> {
    fn process_type(&mut self, r#type: &mut Type) {
        let Type::Field(field) = r#type else {
            return;
        };

        let module = self.graph.module(self.module);
        let Some(alias) = module.model.resolve_identifier(field.get_namespace()) else {
            return;
        };
        let Some(target) = self.graph.import_target(self.module, alias) else {
            return;
        };
        let name = field.get_type_name().get_type_name().get_name();
        let Some(&id) = self.graph.module(target).interface.types.get(name) else {
            return;
        };
        let Some(fresh) = self.global.get(&(target, id)) else {
            return;
        };

        let mut identifier = field.get_type_name().get_type_name().clone();
        identifier.set_name(fresh.clone());
        let mut type_name = TypeName::new(identifier);
        if let Some(parameters) = field.get_type_name().get_type_parameters() {
            type_name = type_name.with_type_parameters(parameters.clone());
        }
        *r#type = Type::Name(type_name);
    }

    fn process_type_name(&mut self, type_name: &mut TypeName) {
        let identifier = type_name.get_type_name();

        if let Some(id) = self
            .graph
            .module(self.module)
            .model
            .resolve_type(identifier)
        {
            if let Some(fresh) = self.local.get(&id) {
                type_name.mutate_type_name().set_name(fresh.clone());
            }
            return;
        }

        if let Ok((target, id)) = self
            .graph
            .resolve_imported_type(self.module, identifier.get_name())
        {
            if let Some(fresh) = self.global.get(&(target, id)) {
                type_name.mutate_type_name().set_name(fresh.clone());
            }
        }
    }
}

struct TypeReferenceCollector<'a> {
    model: &'a crate::semantic::SemanticModel,
    ids: Vec<TypeId>,
}

impl NodeProcessor for TypeReferenceCollector<'_> {
    fn process_type_name(&mut self, type_name: &mut TypeName) {
        if let Some(id) = self.model.resolve_type(type_name.get_type_name()) {
            self.ids.push(id);
        }
    }
}

fn referenced_types(model: &crate::semantic::SemanticModel, r#type: &Type) -> Vec<TypeId> {
    let mut collector = TypeReferenceCollector {
        model,
        ids: Vec::new(),
    };
    let mut r#type = r#type.clone();
    DefaultVisitor::visit_type(&mut r#type, &mut collector);
    collector.ids
}

struct LocalTypeExpressionCollector<'a> {
    model: &'a crate::semantic::SemanticModel,
    found: bool,
}

impl NodeProcessor for LocalTypeExpressionCollector<'_> {
    fn process_variable_expression(&mut self, identifier: &mut Identifier) {
        if self.found {
            return;
        }
        if let Some(symbol) = self.model.resolve_identifier(identifier) {
            if self.model.symbol(symbol).kind != SymbolKind::Global {
                self.found = true;
            }
        }
    }
}

fn statement_has_local_type_expression(
    statement: &Statement,
    model: &crate::semantic::SemanticModel,
) -> bool {
    let mut statement = statement.clone();
    let mut collector = LocalTypeExpressionCollector {
        model,
        found: false,
    };
    DefaultVisitor::visit_statement(&mut statement, &mut collector);
    collector.found
}

struct ExtractedDeclaration {
    id: TypeId,
    name: String,
    exported: bool,
    statement: Statement,
}

fn hoist_exported_types(
    graph: &mut MultiModuleModel,
    root: ModuleId,
    order: &[ModuleId],
    names: &mut NameGenerator,
) -> Result<Vec<Statement>, BundleError> {
    // Reject duplicate exported type names across all modules (and the root).
    let mut owner: HashMap<String, ModuleId> = HashMap::new();
    for module in graph.iter_ids() {
        let interface = &graph.module(module).interface;
        for name in interface.types.keys() {
            if let Some(previous) = owner.insert(name.clone(), module) {
                if previous != module {
                    return Err(BundleError::DuplicateExportedType { name: name.clone() });
                }
            }
        }
    }

    // Extract each module's top-level type declarations and decide which move
    // to the root: exported types plus the local types they depend on.
    let mut extracted: HashMap<ModuleId, Vec<ExtractedDeclaration>> = HashMap::new();
    let mut hoisted_flags: HashMap<ModuleId, Vec<bool>> = HashMap::new();
    let mut local_mappings: HashMap<ModuleId, HashMap<TypeId, String>> = HashMap::new();
    let mut global_mapping: HashMap<(ModuleId, TypeId), String> = HashMap::new();

    for &module_id in order.iter().filter(|module| **module != root) {
        let module = graph.module_mut(module_id);
        let model = &module.model;

        let mut declarations = Vec::new();
        let mut rest = Vec::new();

        for statement in module.block.take_statements() {
            if let Statement::TypeDeclaration(declaration) = &statement {
                let name = declaration.get_name().get_name().clone();
                let id = model.resolve_type(declaration.get_name()).ok_or_else(|| {
                    BundleError::Module(ModuleError::UnboundExport { name: name.clone() })
                })?;
                declarations.push(ExtractedDeclaration {
                    id,
                    name,
                    exported: declaration.is_exported(),
                    statement,
                });
            } else {
                rest.push(statement);
            }
        }
        module.block.set_statements(rest);

        let index_by_id: HashMap<TypeId, usize> = declarations
            .iter()
            .enumerate()
            .map(|(index, declaration)| (declaration.id, index))
            .collect();

        let mut dependencies: Vec<Vec<usize>> = vec![Vec::new(); declarations.len()];
        for (index, declaration) in declarations.iter().enumerate() {
            let Statement::TypeDeclaration(statement) = &declaration.statement else {
                continue;
            };
            for referenced in referenced_types(model, statement.get_type()) {
                if let Some(&dependency) = index_by_id.get(&referenced) {
                    dependencies[index].push(dependency);
                }
            }
        }

        let mut hoisted: HashSet<usize> = HashSet::new();
        let mut stack: Vec<usize> = declarations
            .iter()
            .enumerate()
            .filter(|(_, declaration)| declaration.exported)
            .map(|(index, _)| index)
            .collect();
        while let Some(index) = stack.pop() {
            if hoisted.insert(index) {
                stack.extend(dependencies[index].iter().copied());
            }
        }

        for &index in &hoisted {
            let declaration = &declarations[index];
            if statement_has_local_type_expression(&declaration.statement, model) {
                return Err(BundleError::TypeExpressionCapturesLocal {
                    module: module.key.clone(),
                    name: declaration.name.clone(),
                });
            }
        }

        let mut mapping = HashMap::new();
        let mut flags = vec![false; declarations.len()];
        for &index in &hoisted {
            let declaration = &declarations[index];
            let name = declaration.name.clone();
            let fresh = names
                .generate_with_prefix(format!("__R4_TYPE_{name}"))
                .expect("the reserved prefix is a valid identifier");
            global_mapping.insert((module_id, declaration.id), fresh.clone());
            mapping.insert(declaration.id, fresh);
            flags[index] = true;
        }

        extracted.insert(module_id, declarations);
        hoisted_flags.insert(module_id, flags);
        local_mappings.insert(module_id, mapping);
    }

    // Rename references and move the hoisted declarations to the root.
    let mut hoisted_statements: Vec<Statement> = Vec::new();

    for &module_id in order.iter().filter(|module| **module != root) {
        let declarations = extracted
            .remove(&module_id)
            .expect("every module was extracted");
        let flags = hoisted_flags
            .remove(&module_id)
            .expect("every module has hoisted flags");
        let mapping = local_mappings
            .remove(&module_id)
            .expect("every module has a type mapping");

        let mut block = mem::take(&mut graph.module_mut(module_id).block);
        let mut rebuilt: Vec<Statement> = Vec::new();

        for (index, declaration) in declarations.into_iter().enumerate() {
            let ExtractedDeclaration {
                id, mut statement, ..
            } = declaration;
            if flags[index] {
                if let Statement::TypeDeclaration(declaration) = &mut statement {
                    declaration.remove_exported();
                    if let Some(fresh) = mapping.get(&id) {
                        declaration.mutate_name().set_name(fresh.clone());
                    }
                }
                rename_statement(graph, module_id, &mapping, &global_mapping, &mut statement);
                hoisted_statements.push(statement);
            } else {
                rebuilt.push(statement);
            }
        }

        rebuilt.extend(block.take_statements());
        block.set_statements(rebuilt);
        rename_block(graph, module_id, &mapping, &global_mapping, &mut block);
        graph.module_mut(module_id).block = block;
    }

    {
        let mut root_block = mem::take(&mut graph.module_mut(root).block);
        let empty = HashMap::new();
        rename_block(graph, root, &empty, &global_mapping, &mut root_block);
        graph.module_mut(root).block = root_block;
    }

    Ok(hoisted_statements)
}

fn rename_statement(
    graph: &MultiModuleModel,
    module: ModuleId,
    local: &HashMap<TypeId, String>,
    global: &HashMap<(ModuleId, TypeId), String>,
    statement: &mut Statement,
) {
    let mut renamer = TypeRenamer {
        graph,
        module,
        local,
        global,
    };
    DefaultVisitor::visit_statement(statement, &mut renamer);
}

fn rename_block(
    graph: &MultiModuleModel,
    module: ModuleId,
    local: &HashMap<TypeId, String>,
    global: &HashMap<(ModuleId, TypeId), String>,
    block: &mut Block,
) {
    let mut renamer = TypeRenamer {
        graph,
        module,
        local,
        global,
    };
    DefaultVisitor::visit_block(block, &mut renamer);
}

// ----------------------------------------------------------------------
// Loader construction
// ----------------------------------------------------------------------

struct LoaderConverter {
    load: String,
    base_directory: String,
    module_key: String,
}

impl RequirePathConverter for LoaderConverter {
    fn convert(&self, path: &str) -> Option<Expression> {
        let normalized = crate::modules::normalize_require_path(path, &self.base_directory);
        Some(
            FunctionCall::from_name(self.load.clone())
                .with_argument(StringExpression::from_value(normalized))
                .into(),
        )
    }

    fn convert_instance(&self, segments: &[crate::modules::InstanceSegment]) -> Option<Expression> {
        let normalized = crate::modules::resolve_instance_path(&self.module_key, segments)?;
        Some(
            FunctionCall::from_name(self.load.clone())
                .with_argument(StringExpression::from_value(normalized))
                .into(),
        )
    }
}

fn index_expression(base: &str, key_expression: Expression) -> IndexExpression {
    IndexExpression::new(Prefix::from_name(base), key_expression)
}

fn index_identifier(base: &str, key: &str) -> Expression {
    index_expression(base, Expression::identifier(key)).into()
}

fn store_statement(base: &str, key: &str, value: Expression) -> Statement {
    AssignStatement::from_variable(
        Variable::from(index_expression(base, Expression::identifier(key))),
        value,
    )
    .into()
}

fn build_loader(
    modules: &str,
    cache: &str,
    loaded: &str,
    load: &str,
    key: &str,
    result: &str,
) -> Statement {
    let cached_check = IfStatement::create(
        index_identifier(loaded, key),
        Block::from(ReturnStatement::one(index_identifier(cache, key))),
    );

    let module_call =
        FunctionCall::from_prefix(index_expression(modules, Expression::identifier(key)))
            .with_argument(Expression::identifier(key));
    let compute = VariableAssignment::from_variable(result).with_value(module_call);
    let store_cache = store_statement(cache, key, Expression::identifier(result));
    let store_loaded = store_statement(loaded, key, Expression::from(true));
    let return_result = ReturnStatement::one(Expression::identifier(result));

    let mut body = Block::default();
    body.push_statement(cached_check);
    body.push_statement(compute);
    body.push_statement(store_cache);
    body.push_statement(store_loaded);
    body.set_last_statement(return_result);

    let function = FunctionAssignment::new(load, body, vec![TypedIdentifier::new(key)], false);

    function.into()
}

fn build_module_definition(modules: &str, path: &str, block: Block) -> Statement {
    let variable = Variable::from(index_expression(
        modules,
        StringExpression::from_value(path).into(),
    ));
    // A module is a chunk; its top-level `...` is its own varargs. The loader
    // invokes it with the normalized module key, matching Lua's module loader
    // convention and keeping `local name = ...` useful.
    let function = FunctionExpression::from_block(block).variadic();

    AssignStatement::from_variable(variable, Expression::from(function)).into()
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::modules::MemoryModuleProvider;
    use crate::rules::test_support::{analyze, generate, parse};
    use crate::semantic::SemanticAnalyzer;

    #[test]
    fn bundles_required_modules() {
        let (mut block, model) = analyze("local math = require('./math')\nreturn math.add(1, 2)");
        let mut provider = MemoryModuleProvider::new();
        provider.insert(
            "math",
            "local function add(a, b) return a + b end\nreturn { add = add }",
        );

        let bundled = bundle_modules(&mut block, &model, &provider).expect("bundling must succeed");
        assert_eq!(bundled, 1);

        let output = generate(&block);
        assert!(output.contains("__R4_MODULES"), "unexpected: {output}");
        assert!(!output.contains("require("), "unexpected: {output}");
        assert!(output.contains("['math']"), "unexpected: {output}");

        let reparsed = parse(&output);
        let new_model = SemanticAnalyzer::new()
            .analyze(&reparsed)
            .expect("bundled code must analyze");
        assert!(
            new_model.symbols.iter().any(|symbol| symbol.name == "math"),
            "the module binding must still be declared: {output}"
        );
        assert!(
            new_model
                .symbols
                .iter()
                .any(|symbol| symbol.name == "__R4_VALUE_math_add" && symbol.read_count >= 1),
            "the exported value must be statically linked and read: {output}"
        );
    }

    #[test]
    fn bundles_namespace_qualified_types() {
        let (mut block, model) =
            analyze("local types = require('./types')\ntype Local = types.Box<number>\nreturn 0");
        let mut provider = MemoryModuleProvider::new();
        provider.insert("types", "export type Box<T> = { value: T }\nreturn {}");

        let bundled = bundle_modules(&mut block, &model, &provider).expect("bundling must succeed");
        assert_eq!(bundled, 1);

        let output = generate(&block);
        assert!(
            output.contains("__R4_TYPE_Box<number>"),
            "the qualified type was not rewritten: {output}"
        );
        assert!(
            !output.contains("types.__R4_TYPE_"),
            "a qualified type was corrupted: {output}"
        );

        crate::Parser::default()
            .luau()
            .parse_analyzed(&output)
            .unwrap_or_else(|error| panic!("bundled types do not analyze: {error}\n{output}"));
    }

    #[test]
    fn rejects_exported_typeof_of_a_module_local() {
        let (mut block, model) = analyze("local module = require('./module')\nreturn module");
        let mut provider = MemoryModuleProvider::new();
        provider.insert(
            "module",
            "local value = 1\nexport type Captured = typeof(value)\nreturn {}",
        );

        let error = bundle_modules(&mut block, &model, &provider)
            .expect_err("a hoisted type must not capture a module local");

        assert!(
            matches!(
                error,
                BundleError::TypeExpressionCapturesLocal { ref module, ref name }
                    if module == "module" && name == "Captured"
            ),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn bundles_modules_with_chunk_varargs() {
        let (mut block, model) = analyze("local module = require('./module')\nreturn module");
        let mut provider = MemoryModuleProvider::new();
        provider.insert("module", "local name = ...\nreturn { name = name }");

        bundle_modules(&mut block, &model, &provider).expect("chunk varargs must bundle");

        let output = generate(&block);
        assert!(output.contains("function(...)"), "unexpected: {output}");
        assert!(
            output.contains("__R4_MODULES[__R4_KEY](__R4_KEY)"),
            "the module key was not forwarded: {output}"
        );
        parse(&output);
    }

    #[test]
    fn bundles_nested_modules() {
        let (mut block, model) = analyze("return require('./a')");
        let mut provider = MemoryModuleProvider::new();
        provider.insert("a", "return require('./b')");
        provider.insert("b", "return 1");

        let bundled = bundle_modules(&mut block, &model, &provider).expect("bundling must succeed");
        assert_eq!(bundled, 2);

        let output = generate(&block);
        assert!(output.contains("['a']"), "unexpected: {output}");
        assert!(output.contains("['b']"), "unexpected: {output}");
        assert!(!output.contains("require("), "unexpected: {output}");
    }

    #[test]
    fn reports_missing_modules() {
        let (mut block, model) = analyze("return require('./missing')");
        let provider = MemoryModuleProvider::new();
        let error = bundle_modules(&mut block, &model, &provider)
            .expect_err("a missing module must be reported");

        assert!(matches!(
            error,
            BundleError::MissingModule { ref path } if path == "missing"
        ));
    }

    #[test]
    fn reports_cyclic_modules() {
        let (mut block, model) = analyze("return require('./a')");
        let mut provider = MemoryModuleProvider::new();
        provider.insert("a", "return require('./b')");
        provider.insert("b", "return require('./a')");

        let error =
            bundle_modules(&mut block, &model, &provider).expect_err("a cycle must be reported");

        assert!(matches!(error, BundleError::CyclicRequire { .. }));
    }

    #[test]
    fn reports_non_literal_requires() {
        let (mut block, model) = analyze("return require(path)");
        let provider = MemoryModuleProvider::new();
        let error = bundle_modules(&mut block, &model, &provider)
            .expect_err("a dynamic require must be reported");

        assert!(matches!(
            error,
            BundleError::NonLiteralRequire { module: None, .. }
        ));
    }

    #[test]
    fn ignores_shadowed_require() {
        let code = "local require = function(path) return path end\nreturn require('./x')";
        let (mut block, model) = analyze(code);
        let provider = MemoryModuleProvider::new();

        let bundled = bundle_modules(&mut block, &model, &provider).expect("no require to bundle");
        assert_eq!(bundled, 0);
        assert!(generate(&block).contains("require("));
    }
}
