//! Tests for the multi-tree semantic layer, the module resolver and
//! identity-based cross-module resolution.

use r4::generator::{LuaGenerator, ReadableLuaGenerator};
use r4::modules::{MemoryModuleProvider, ModuleResolver, ResolveError};
use r4::nodes::{Block, FunctionCall, Prefix};
use r4::process::{ImmutableProcessor, ImmutableVisitor, Walk};
use r4::rules::require::{bundle_modules, BundleError};
use r4::semantic::{
    extract_interface, ModuleError, ModuleInterface, MultiModuleModel, SemanticAnalyzer,
    SemanticModel, SymbolId,
};
use r4::Parser;

fn analyze(code: &str) -> (Block, SemanticModel) {
    Parser::default()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("failed to analyze `{code}`: {error}"))
}

fn analyzed_require_call(code: &str) -> (Block, FunctionCall, SemanticModel) {
    struct Finder {
        call: Option<FunctionCall>,
    }

    impl ImmutableProcessor for Finder {
        fn process_function_call(&mut self, call: &FunctionCall) {
            if self.call.is_some() {
                return;
            }
            let prefix_is_require = matches!(
                call.get_prefix(),
                Prefix::Identifier(identifier) if identifier.get_name() == r4::modules::REQUIRE_NAME
            );
            let method_is_require = call
                .get_method()
                .is_some_and(|method| method.get_name() == r4::modules::REQUIRE_NAME);
            if prefix_is_require || method_is_require {
                self.call = Some(call.clone());
            }
        }
    }

    let (block, model) = analyze(code);
    let mut finder = Finder { call: None };
    Walk::visit_block(&block, &mut finder);
    let call = finder
        .call
        .unwrap_or_else(|| panic!("no require call in `{code}`"));
    (block, call, model)
}

fn naming_path(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

fn interface_of(code: &str) -> ModuleInterface {
    let (block, model) = analyze(code);
    extract_interface(&block, &model).expect("interface extraction must succeed")
}

fn symbol_named(model: &SemanticModel, name: &str) -> SymbolId {
    model
        .symbols
        .iter()
        .find(|symbol| symbol.name == name)
        .unwrap_or_else(|| panic!("symbol `{name}` must exist"))
        .id
}

#[test]
fn interface_extracts_inline_returned_table() {
    let interface = interface_of(
        "local function add(a, b) return a + b end\nreturn { add = add, value = 1, [\"key\"] = 2 }",
    );

    assert!(interface.has_value("add"));
    assert!(interface.has_value("value"));
    assert!(interface.has_value("key"));
    assert!(interface.value_symbol("add").is_some());
    assert_eq!(interface.value_symbol("value"), None);
    assert!(!interface.has_early_return);
}

#[test]
fn interface_marks_non_final_returns() {
    for code in [
        "if condition then return { x = 99 } end\nreturn { x = 1 }",
        "do return { x = 99 } end\nreturn { x = 1 }",
        "while condition do return { x = 99 } end\nreturn { x = 1 }",
        "for i = 1, 2 do return { x = 99 } end\nreturn { x = 1 }",
    ] {
        assert!(interface_of(code).has_early_return, "`{code}`");
    }

    for code in [
        "local function f() return { x = 99 } end\nreturn { x = f }",
        "return { x = 1 }",
    ] {
        assert!(!interface_of(code).has_early_return, "`{code}`");
    }
}

#[test]
fn an_early_returning_module_is_not_statically_value_linked() {
    let (mut block, model) = analyze("local module = require('./module')\nreturn module.x");
    let mut provider = MemoryModuleProvider::new();
    provider.insert(
        "module",
        "if condition then return { x = 99 } end\nreturn { x = 1 }",
    );

    bundle_modules(&mut block, &model, &provider).expect("bundling must succeed");

    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(&block);
    let output = generator.into_string();
    assert!(
        !output.contains("__R4_VALUE_module_x"),
        "an early return must withhold static value linking:\n{output}"
    );
}

#[test]
fn interface_extracts_mutated_returned_table() {
    let interface =
        interface_of("local t = {}\nfunction t.f() end\nt.count = 1\nt[\"x\"] = 2\nreturn t");

    assert!(interface.has_value("f"));
    assert!(interface.has_value("count"));
    assert!(interface.has_value("x"));
}

#[test]
fn interface_extracts_single_value_export() {
    let interface = interface_of("local function f() end\nreturn f");

    assert!(interface.values.is_empty());
    assert!(interface.value.is_some());
}

#[test]
fn interface_exposes_exported_types_only() {
    let interface = interface_of("export type Point = number\ntype Hidden = string\nreturn 1");

    assert!(interface.type_alias("Point").is_some());
    assert_eq!(interface.type_alias("Hidden"), None);
}

#[test]
fn imported_type_resolves_by_identity() {
    let (a_block, a_model) = analyze("export type Point = number\nreturn 1");
    let (b_block, b_model) = analyze("local a = require('./a')\nreturn a");

    let mut graph = MultiModuleModel::new();
    let a = graph.add_module("a", a_block, a_model).expect("module a");
    let b = graph.add_module("b", b_block, b_model).expect("module b");

    let alias = symbol_named(&graph.module(b).model, "a");
    graph.bind_import(b, alias, a);

    let (target, id) = graph
        .resolve_imported_type(b, "Point")
        .expect("Point must resolve through the import");
    assert_eq!(target, a);
    assert_eq!(graph.module(a).interface.type_alias("Point"), Some(id));
    assert_eq!(graph.modules_exporting_type("Point"), vec![a]);
}

#[test]
fn unknown_and_ambiguous_imported_types_are_typed_errors() {
    let (a_block, a_model) = analyze("export type Point = number\nreturn 1");
    let (c_block, c_model) = analyze("export type Point = string\nreturn 1");
    let (b_block, b_model) =
        analyze("local a = require('./a')\nlocal c = require('./c')\nreturn a, c");

    let mut graph = MultiModuleModel::new();
    let a = graph.add_module("a", a_block, a_model).expect("module a");
    let c = graph.add_module("c", c_block, c_model).expect("module c");
    let b = graph.add_module("b", b_block, b_model).expect("module b");

    let alias_a = symbol_named(&graph.module(b).model, "a");
    let alias_c = symbol_named(&graph.module(b).model, "c");

    // No import yet: the type is unknown to b.
    assert!(matches!(
        graph.resolve_imported_type(b, "Point"),
        Err(ModuleError::UnknownImportedType { .. })
    ));

    graph.bind_import(b, alias_a, a);
    assert_eq!(
        graph.resolve_imported_type(b, "Point"),
        Ok((a, graph.module(a).interface.type_alias("Point").unwrap()))
    );

    graph.bind_import(b, alias_c, c);
    assert!(matches!(
        graph.resolve_imported_type(b, "Point"),
        Err(ModuleError::AmbiguousImportedType { .. })
    ));
}

#[test]
fn two_aliases_of_one_module_are_not_ambiguous() {
    let (a_block, a_model) = analyze("export type Point = number\nreturn 1");
    let (b_block, b_model) =
        analyze("local a1 = require('./a')\nlocal a2 = require('./a')\nreturn a1, a2");

    let mut graph = MultiModuleModel::new();
    let a = graph.add_module("a", a_block, a_model).expect("module a");
    let b = graph.add_module("b", b_block, b_model).expect("module b");

    let alias1 = symbol_named(&graph.module(b).model, "a1");
    let alias2 = symbol_named(&graph.module(b).model, "a2");
    graph.bind_import(b, alias1, a);
    graph.bind_import(b, alias2, a);

    let (target, id) = graph
        .resolve_imported_type(b, "Point")
        .expect("two aliases of one module are not ambiguous");
    assert_eq!(target, a);
    assert_eq!(graph.module(a).interface.type_alias("Point"), Some(id));
}

#[test]
fn imported_value_resolves_by_identity() {
    let (a_block, a_model) =
        analyze("local function add(a, b) return a + b end\nreturn { add = add }");
    let (b_block, b_model) = analyze("local a = require('./a')\nreturn a.add(1, 2)");

    let mut graph = MultiModuleModel::new();
    let a = graph.add_module("a", a_block, a_model).expect("module a");
    let b = graph.add_module("b", b_block, b_model).expect("module b");

    let alias = symbol_named(&graph.module(b).model, "a");
    let add = symbol_named(&graph.module(a).model, "add");
    graph.bind_import(b, alias, a);

    assert_eq!(graph.resolve_imported_value(b, alias, "add"), Ok(Some(add)));
    assert!(matches!(
        graph.resolve_imported_value(b, alias, "missing"),
        Err(ModuleError::UnknownExport { .. })
    ));
    assert!(matches!(
        graph.resolve_imported_value(b, add, "add"),
        Err(ModuleError::UnknownImportAlias { .. })
    ));
}

#[test]
fn resolver_binds_imports_in_topological_order() {
    let mut provider = MemoryModuleProvider::new();
    provider.insert("a", "local b = require('./b')\nreturn b");
    provider.insert("b", "return 1");

    let (root, root_model) = analyze("return require('./a')");
    let resolved = ModuleResolver::new(&provider)
        .resolve(root, root_model, "<root>")
        .expect("resolution must succeed");

    let a = resolved.graph.module_by_key("a").expect("module a");
    let b = resolved.graph.module_by_key("b").expect("module b");

    // Dependencies come before their dependents; the root is last.
    let order: Vec<_> = resolved
        .order
        .iter()
        .map(|id| resolved.graph.module(*id).key.clone())
        .collect();
    assert_eq!(
        order,
        vec!["b".to_owned(), "a".to_owned(), "<root>".to_owned()]
    );

    let alias = symbol_named(&resolved.graph.module(a).model, "b");
    assert_eq!(resolved.graph.import_target(a, alias), Some(b));
}

#[test]
fn resolver_reports_missing_and_cyclic_modules() {
    let (root, root_model) = analyze("return require('./missing')");
    let provider = MemoryModuleProvider::new();
    let error = ModuleResolver::new(&provider)
        .resolve(root, root_model, "<root>")
        .expect_err("a missing module must be reported");
    assert!(matches!(error, ResolveError::MissingModule { ref path } if path == "missing"));

    let mut provider = MemoryModuleProvider::new();
    provider.insert("a", "local b = require('./b')\nreturn b");
    provider.insert("b", "local a = require('./a')\nreturn a");
    let (root, root_model) = analyze("return require('./a')");
    let error = ModuleResolver::new(&provider)
        .resolve(root, root_model, "<root>")
        .expect_err("a cycle must be reported");
    assert!(matches!(error, ResolveError::CyclicRequire { .. }));
}

#[test]
fn bundling_respects_private_type_shadowing() {
    let mut provider = MemoryModuleProvider::new();
    provider.insert("a", "export type Public = number\nreturn 1");
    provider.insert(
        "b",
        "local a = require('./a')\ntype Public = string\nlocal x: Public = 'x'\nreturn a",
    );

    let (mut block, model) = analyze("return require('./b')");
    bundle_modules(&mut block, &model, &provider).expect("bundling must succeed");

    let output = generate(&block);
    assert!(
        output.contains("type Public = string"),
        "the private local type must not be retargeted: {output}"
    );
    assert!(
        output.contains("type __R4_TYPE_Public = number"),
        "{output}"
    );

    let reparsed = Parser::default().parse(&output).expect("output reparses");
    SemanticAnalyzer::new()
        .strict_types()
        .analyze(&reparsed)
        .expect("shadowed types must resolve strictly");
}

#[test]
fn bundling_discovers_requires_in_prefix_position() {
    let mut provider = MemoryModuleProvider::new();
    provider.insert("a", "return { value = 1 }");

    let (mut block, model) = analyze("local value = require('./a').value\nreturn value");
    let count = bundle_modules(&mut block, &model, &provider).expect("bundling must succeed");
    assert_eq!(count, 1, "the prefix-position require must be discovered");

    let output = generate(&block);
    assert!(
        !output.contains("require("),
        "the prefix-position require must be converted: {output}"
    );
}

#[test]
fn bundling_rejects_unimported_type_references() {
    let mut provider = MemoryModuleProvider::new();
    provider.insert("a", "export type Public = number\nreturn 1");
    provider.insert("b", "type Local = Public\nreturn 1");

    let (mut block, model) = analyze("return require('./a') + require('./b')");
    let error = bundle_modules(&mut block, &model, &provider)
        .expect_err("a type from an unimported module must be rejected");

    assert!(matches!(
        error,
        BundleError::UnimportedType { ref name, .. } if name == "Public"
    ));
}

#[test]
fn bundling_rejects_ambiguous_imported_types() {
    let mut provider = MemoryModuleProvider::new();
    provider.insert("a", "export type Point = number\nreturn 1");
    provider.insert("c", "export type Point = string\nreturn 1");
    provider.insert(
        "b",
        "local a = require('./a')\nlocal c = require('./c')\ntype Local = Point\nreturn a, c",
    );

    let (mut block, model) = analyze("return require('./b')");
    let error = bundle_modules(&mut block, &model, &provider)
        .expect_err("an ambiguous imported type must be rejected");

    assert!(matches!(
        error,
        BundleError::Module(ModuleError::AmbiguousImportedType { ref name, .. }) if name == "Point"
    ));
}

fn generate(block: &Block) -> String {
    use r4::generator::{LuaGenerator, ReadableLuaGenerator};

    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

#[test]
fn filesystem_provider_paths_and_accessors() {
    use r4::modules::FileSystemModuleProvider;
    use std::path::{Path, PathBuf};

    let provider = FileSystemModuleProvider::with_extension("/tmp/r4-root", "lua");
    assert_eq!(provider.root(), Path::new("/tmp/r4-root"));
    assert_eq!(provider.extension(), "lua");
    assert_eq!(provider.extensions(), ["lua".to_owned()]);

    let provider = provider
        .with_extensions(["lua", "luau"])
        .with_module_folders(["init"]);
    assert_eq!(provider.extensions().len(), 2);

    // A key without a file extension is only tried with suffixes.
    let candidates = provider.candidate_paths("pkg/util");
    assert!(candidates.iter().all(|path| path.extension().is_some()));

    // A key that already has an extension also tries the literal path first.
    let literal = provider.candidate_paths("pkg/util.lua");
    assert_eq!(
        literal.first(),
        Some(&PathBuf::from("/tmp/r4-root/pkg/util.lua"))
    );

    // Current-directory components are ignored; `..` escapes are rejected.
    let _ = provider.candidate_paths("./pkg/./util");
    assert!(provider.candidate_paths("../etc/passwd").is_empty());
    assert!(provider.path_for("does/not/exist").is_none());
}

#[test]
fn memory_provider_and_analysis_cache() {
    use r4::modules::{AnalysisCache, AnalyzedModule, MemoryModuleProvider, ModuleProvider};

    let mut provider = MemoryModuleProvider::new();
    provider.insert("a", "return 1");
    assert_eq!(
        provider.load("a").expect("load succeeds"),
        Some("return 1".to_owned())
    );
    assert_eq!(provider.load("missing").expect("load succeeds"), None);

    let (block, model) = analyze("return 1");
    let mut cache = AnalysisCache::new();
    assert!(cache.is_empty());
    let stored = cache.insert(AnalyzedModule {
        source: "return 1".to_owned(),
        block,
        model,
    });
    assert_eq!(cache.len(), 1);
    assert!(cache.get("return 1").is_some());
    assert!(cache.get("other").is_none());
    assert_eq!(stored.source, "return 1");
    cache.clear();
    assert!(cache.is_empty());
}

#[test]
fn analysis_cache_is_bounded() {
    use r4::modules::{AnalysisCache, AnalyzedModule};

    let mut cache = AnalysisCache::with_capacity(2);
    assert_eq!(cache.capacity(), 2);
    for index in 0..3 {
        let source = format!("return {index}");
        let (block, model) = analyze(&source);
        cache.insert(AnalyzedModule {
            source,
            block,
            model,
        });
    }
    assert_eq!(cache.len(), 2, "the cache must evict to its capacity");
    assert!(
        cache.get("return 0").is_none(),
        "the oldest entry is evicted"
    );
    assert!(cache.get("return 1").is_some());
    assert!(cache.get("return 2").is_some());

    cache.set_capacity(1);
    assert_eq!(cache.len(), 1);
    assert!(cache.get("return 2").is_some(), "the newest entry survives");

    let mut disabled = AnalysisCache::with_capacity(0);
    let (block, model) = analyze("return 9");
    disabled.insert(AnalyzedModule {
        source: "return 9".to_owned(),
        block,
        model,
    });
    assert_eq!(disabled.len(), 0, "a zero-capacity cache stores nothing");
    assert!(disabled.get("return 9").is_none());
}

#[test]
fn classifies_require_call_shapes() {
    use r4::modules::{classify_require_call, resolve_instance_path, InstanceSegment, RequireCall};
    use r4::nodes::{Expression, FunctionCall, Statement};

    fn call_and_model(code: &str) -> (FunctionCall, SemanticModel) {
        let (block, model) = analyze(code);
        for statement in block.iter_statements() {
            if let Statement::LocalAssign(assign) = statement {
                for value in assign.iter_values() {
                    if let Expression::Call(call) = value {
                        return ((**call).clone(), model);
                    }
                }
            }
        }
        panic!("no call in `{code}`");
    }

    let (call, model) = call_and_model("local x = require(\"a.b\")");
    assert_eq!(
        classify_require_call(&call, &model),
        RequireCall::Path {
            path: "a.b".to_owned()
        }
    );

    let (call, model) = call_and_model("local x = require(script.Parent.Util)");
    let RequireCall::Instance { segments } = classify_require_call(&call, &model) else {
        panic!("expected an instance path");
    };
    assert!(!segments.is_empty());

    let (call, model) = call_and_model("local x = require(game:GetService(\"Players\"))");
    let RequireCall::Instance { segments } = classify_require_call(&call, &model) else {
        panic!("expected a service path");
    };
    assert!(segments.contains(&InstanceSegment::Service("Players".to_owned())));

    let (call, model) = call_and_model("local x = require(name)");
    assert_eq!(
        classify_require_call(&call, &model),
        RequireCall::NonLiteral
    );

    let (call, model) = call_and_model("local x = require({})");
    assert_eq!(
        classify_require_call(&call, &model),
        RequireCall::NonLiteral
    );

    let (call, model) = call_and_model("local x = require(\"a\", \"b\")");
    assert_eq!(
        classify_require_call(&call, &model),
        RequireCall::NonLiteral
    );

    let (call, model) = call_and_model("local x = notrequire(\"a\")");
    assert_eq!(
        classify_require_call(&call, &model),
        RequireCall::NotRequire
    );

    // String-call syntax and index/parenthesized instance paths.
    let (call, model) = call_and_model("local x = require \"a.b\"");
    assert_eq!(
        classify_require_call(&call, &model),
        RequireCall::Path {
            path: "a.b".to_owned()
        }
    );

    let (call, model) = call_and_model("local x = require(script[\"Child\"])");
    let RequireCall::Instance { segments } = classify_require_call(&call, &model) else {
        panic!("expected an instance path");
    };
    assert!(segments.contains(&InstanceSegment::Child("Child".to_owned())));

    // A statically-known string index extends the path; a dynamic one does not.
    let (call, model) = call_and_model("local x = require(script[\"Child\"].Grandchild)");
    let RequireCall::Instance { segments } = classify_require_call(&call, &model) else {
        panic!("expected an instance path");
    };
    assert_eq!(
        segments,
        vec![
            InstanceSegment::Child("Child".to_owned()),
            InstanceSegment::Child("Grandchild".to_owned()),
        ]
    );
    let (call, model) = call_and_model("local x = require(script[child].Grandchild)");
    let _ = classify_require_call(&call, &model);

    let (call, model) = call_and_model("local x = require((script).Child)");
    let RequireCall::Instance { segments } = classify_require_call(&call, &model) else {
        panic!("expected an instance path");
    };
    assert!(!segments.is_empty());

    for code in [
        "local x = require(script:FindFirstChild(\"Child\"))",
        "local x = require(script:WaitForChild(\"Child\"))",
        "local x = require(script.Parent.Parent)",
    ] {
        let (call, model) = call_and_model(code);
        let _ = classify_require_call(&call, &model);
    }

    let path = resolve_instance_path(
        "script",
        &[
            InstanceSegment::Parent,
            InstanceSegment::Child("Util".to_owned()),
        ],
    );
    assert!(path.is_some());
    let _ = resolve_instance_path("script", &[InstanceSegment::Service("Players".to_owned())]);
    let _ = resolve_instance_path("a/b", &[InstanceSegment::Parent]);
}

#[test]
fn module_and_bundle_errors_render() {
    use r4::modules::{ModuleLoadError, ResolveError};
    use r4::rules::require::BundleError;

    let load = ModuleLoadError::Read {
        key: "a".to_owned(),
        message: "io".to_owned(),
    };
    assert_eq!(load.code(), "module/read");
    assert!(!load.to_string().is_empty());

    let resolve_errors = [
        ResolveError::MissingModule {
            path: "a".to_owned(),
        },
        ResolveError::CyclicRequire {
            path: "a".to_owned(),
        },
        ResolveError::NonLiteralRequire {
            module: "a".to_owned(),
            line: Some(3),
        },
        ResolveError::NonLiteralRequire {
            module: "a".to_owned(),
            line: None,
        },
        ResolveError::ModuleLoad {
            error: load.clone(),
        },
    ];
    for error in resolve_errors {
        assert!(!error.code().is_empty());
        assert!(!error.to_string().is_empty());
        let _ = error.to_diagnostic();
    }

    let bundle_errors = [
        BundleError::MissingModule {
            path: "a".to_owned(),
        },
        BundleError::CyclicRequire {
            path: "a".to_owned(),
        },
        BundleError::NonLiteralRequire {
            module: Some("a".to_owned()),
            line: Some(2),
        },
        BundleError::NonLiteralRequire {
            module: None,
            line: None,
        },
        BundleError::DuplicateExportedType {
            name: "T".to_owned(),
        },
        BundleError::UnimportedType {
            module: "a".to_owned(),
            name: "T".to_owned(),
        },
        BundleError::ModuleLoad { error: load },
    ];
    for error in bundle_errors {
        assert!(!error.to_string().is_empty());
    }
}

#[test]
fn multi_module_model_accessors() {
    use r4::semantic::{MultiModuleModel, ScopeRef, SymbolRef};

    let mut graph = MultiModuleModel::new();
    assert!(graph.is_empty());
    assert_eq!(graph.len(), 0);
    assert_eq!(graph.iter_ids().count(), 0);

    let (block_a, model_a) = analyze("print(1)\nlocal x = 1\nreturn x");
    let (block_b, model_b) = analyze("print(2)\ndo local y = 1 end\nreturn 2");
    let a = graph.add_module("a", block_a, model_a).expect("module a");
    let b = graph.add_module("b", block_b, model_b).expect("module b");

    assert_eq!(graph.len(), 2);
    assert!(!graph.is_empty());
    assert_eq!(graph.iter_ids().count(), 2);
    assert_eq!(graph.module(a).key, "a");
    assert_eq!(graph.module_by_key("a"), Some(a));
    assert_eq!(graph.module_by_key("missing"), None);

    // The same global unifies across modules.
    let print = graph.global_symbol("print").expect("print is a global");
    assert_eq!(graph.global(print).name, "print");
    assert_eq!(graph.globals().count(), 1);
    let print_a = symbol_named(&graph.module(a).model, "print");
    assert_eq!(graph.global_of(a, print_a), Some(print));
    assert!(graph.same_global((a, print_a), (a, print_a)));

    // Scope navigation reaches the shared global root.
    let root = graph.root_scope();
    assert_eq!(root, ScopeRef::Global);
    assert_eq!(graph.parent_scope(ScopeRef::Global), None);
    assert!(graph.scope(ScopeRef::Global).is_none());
    let file_a = graph.file_scope(a);
    assert!(graph.parent_scope(file_a).is_some());
    assert!(graph.scope(file_a).is_some());
    assert_eq!(
        graph.resolve_in_scope(file_a, "print"),
        Some(SymbolRef::Global(print))
    );
    assert_eq!(
        graph.resolve_in_scope(root, "print"),
        Some(SymbolRef::Global(print))
    );
    let _ = graph.parent_scope(graph.file_scope(b));
    let _ = graph.display_symbol(SymbolRef::Global(print));

    // A nested scope has a module-scoped parent.
    let (block_c, model_c) = analyze("do local z = 1 end\nreturn 3");
    let c = graph.add_module("c", block_c, model_c).expect("module c");
    let mut nested = None;
    for (scope_id, scope) in graph.module(c).model.scopes.iter().enumerate() {
        if scope.kind == r4::semantic::ScopeKind::Block {
            nested = Some(r4::semantic::ScopeId(scope_id as u32));
        }
    }
    if let Some(nested) = nested {
        let scope_ref = ScopeRef::Module {
            module: c,
            scope: nested,
        };
        assert!(graph.scope(scope_ref).is_some());
        assert!(graph.parent_scope(scope_ref).is_some());
    }
    let _ = graph.whole_program_index();
}

#[test]
fn classifies_additional_require_shapes() {
    use r4::modules::{classify_require_call, resolve_instance_path, InstanceSegment, RequireCall};
    use r4::nodes::{Expression, FunctionCall, Statement};

    fn call_and_model(code: &str) -> (FunctionCall, SemanticModel) {
        let (block, model) = analyze(code);
        for statement in block.iter_statements() {
            if let Statement::LocalAssign(assign) = statement {
                for value in assign.iter_values() {
                    if let Expression::Call(call) = value {
                        return ((**call).clone(), model);
                    }
                }
            }
        }
        panic!("no call in `{code}`");
    }

    for (code, expected) in [
        ("local x = require(1)", RequireCall::NonLiteral),
        ("local x = require({})", RequireCall::NonLiteral),
        ("local x = require(script[child])", RequireCall::NonLiteral),
        (
            "local x = require(script:Unknown('X'))",
            RequireCall::NonLiteral,
        ),
        (
            "local x = require(script:FindFirstChild())",
            RequireCall::NonLiteral,
        ),
        ("local x = require(function() end)", RequireCall::NonLiteral),
    ] {
        let (call, model) = call_and_model(code);
        assert_eq!(classify_require_call(&call, &model), expected, "`{code}`");
    }

    // A parenthesized instance path is still recognized.
    let (call, model) = call_and_model("local x = require((script.Child))");
    assert!(matches!(
        classify_require_call(&call, &model),
        RequireCall::Instance { .. }
    ));

    // `require "..."` with an unreadable string falls back to non-literal.
    let (call, model) = call_and_model("local x = require '\\255'");
    assert_eq!(
        classify_require_call(&call, &model),
        RequireCall::NonLiteral
    );

    for (key, segments) in [
        ("a", vec![InstanceSegment::Parent]),
        ("a", Vec::new()),
        (
            "a/b/c",
            vec![InstanceSegment::Parent, InstanceSegment::Parent],
        ),
        (
            "a",
            vec![
                InstanceSegment::Child("b".to_owned()),
                InstanceSegment::Child("c".to_owned()),
            ],
        ),
        ("a", vec![InstanceSegment::Service("X".to_owned())]),
    ] {
        let _ = resolve_instance_path(key, &segments);
    }
}

#[test]
fn multi_module_resolves_identifier_occurrences() {
    use r4::nodes::{Expression, LastStatement};
    use r4::semantic::{MultiModuleModel, SymbolRef};

    let mut graph = MultiModuleModel::new();
    let (block, model) = analyze("local x = 1\nreturn x");
    let a = graph.add_module("a", block, model).expect("module a");

    let Some(LastStatement::Return(statement)) = graph.module(a).block.get_last_statement() else {
        panic!("expected a return statement");
    };
    let Some(Expression::Identifier(identifier)) = statement.iter_expressions().next() else {
        panic!("expected an identifier");
    };
    assert!(matches!(
        graph.resolve_identifier(a, identifier),
        Some(SymbolRef::Local { .. })
    ));

    // An unresolved occurrence returns `None`.
    let fresh = r4::nodes::Identifier::new("never");
    assert_eq!(graph.resolve_identifier(a, &fresh), None);
}

#[test]
fn whole_program_index_accessors() {
    use r4::semantic::MultiModuleModel;

    let mut graph = MultiModuleModel::new();
    let (block_a, model_a) = analyze("print(1)\nlocal x = 1\nreturn x");
    let (block_b, model_b) = analyze("print(2)\nreturn 2");
    let _a = graph.add_module("a", block_a, model_a).expect("module a");
    let _b = graph.add_module("b", block_b, model_b).expect("module b");

    let index = graph.whole_program_index();
    let print = graph.global_symbol("print").expect("print is a global");

    assert!(index.global_count() >= 1);
    assert!(!index.globals().is_empty());
    assert!(index.global(print).is_some());
    assert!(!index.global_uses(print).is_empty());
    assert_eq!(index.global_rank(print), 0);

    assert!(index.local_count() >= 1);
    assert!(!index.locals().is_empty());
    let local = index.local(0).expect("a local");
    assert_eq!(index.local_rank(local), Some(0));
    assert_eq!(index.dense_rank(local), Some(1));
    assert!(!index.is_global(local));
    assert_eq!(index.global_of(local), None);
    assert!(index.dense_len() >= 1);

    assert_eq!(index.type_count(), index.types().len());
    assert_eq!(index.label_count(), index.labels().len());
    let _ = index.type_at(0);
    let _ = index.label_at(0);
}

#[test]
fn whole_program_index_types_and_labels() {
    use r4::semantic::MultiModuleModel;

    let mut typed = MultiModuleModel::new();
    let (block, model) = analyze("type T = number\nlocal x: T = 1\nreturn x");
    let _ = typed.add_module("t", block, model).expect("module t");
    let index = typed.whole_program_index();
    assert_eq!(index.type_count(), index.types().len());
    if let Some(qualified) = index.type_at(0) {
        assert_eq!(index.type_rank(qualified), Some(0));
        let _ = index.type_symbol(&typed, qualified);
    }

    let block = Parser::default()
        .lua52()
        .parse("::top::\ngoto top")
        .expect("parse");
    let model = SemanticAnalyzer::new().analyze(&block).expect("analyze");
    let mut labeled = MultiModuleModel::new();
    let _ = labeled.add_module("l", block, model).expect("module l");
    let index = labeled.whole_program_index();
    assert_eq!(index.label_count(), index.labels().len());
    if let Some(qualified) = index.label_at(0) {
        assert_eq!(index.label_rank(qualified), Some(0));
        let _ = index.goto_label(&labeled, qualified);
    }
}

#[test]
fn resolve_error_variants_render() {
    use r4::modules::ResolveError;
    use r4::semantic::{ModuleError, SemanticAnalyzer};

    let parse_error = Parser::default()
        .parse("local x = ")
        .expect_err("a syntax error");
    let analysis_error = SemanticAnalyzer::new()
        .analyze(
            &Parser::default()
                .lua52()
                .parse("goto missing")
                .expect("parse"),
        )
        .expect_err("a semantic error");

    for error in [
        ResolveError::Parse {
            path: "a".to_owned(),
            error: parse_error,
        },
        ResolveError::Analysis {
            path: "a".to_owned(),
            error: analysis_error,
        },
        ResolveError::Interface(ModuleError::UnboundExport {
            name: "x".to_owned(),
        }),
    ] {
        assert!(!error.to_string().is_empty());
        assert!(error.code().starts_with("module/"));
        let _ = error.to_diagnostic();
    }

    let converted: ResolveError = ModuleError::UnboundExport {
        name: "x".to_owned(),
    }
    .into();
    assert_eq!(converted.code(), "module/interface");
}

#[test]
fn interface_extraction_covers_backing_shapes() {
    let interface = interface_of("local t = { a = 1, b = 2 }\nreturn t");
    assert!(interface.has_value("a"));
    assert!(interface.has_value("b"));

    let interface = interface_of("local a, b = 1, 2\nlocal t = {}\nt.x = 1\nreturn t");
    assert!(interface.has_value("x"));

    let interface = interface_of("local t = {}\nfunction other.f() end\nt.x = 1\nreturn t");
    assert!(interface.has_value("x"));

    let interface = interface_of("local t = {}\nfunction t.f() end\nreturn t");
    assert!(interface.has_value("f"));

    let interface = interface_of("local t = {}\nt.a = 1\nt.b = {}\nreturn t");
    assert!(interface.has_value("a"));
    assert!(interface.has_value("b"));
}

#[test]
fn classifies_instance_edge_cases() {
    use r4::modules::{classify_require_call, resolve_instance_path, InstanceSegment, RequireCall};
    use r4::nodes::{Expression, FunctionCall, Statement};

    fn call_and_model(code: &str) -> (FunctionCall, SemanticModel) {
        let (block, model) = analyze(code);
        for statement in block.iter_statements() {
            if let Statement::LocalAssign(assign) = statement {
                for value in assign.iter_values() {
                    if let Expression::Call(call) = value {
                        return ((**call).clone(), model);
                    }
                }
            }
        }
        panic!("no call in `{code}`");
    }

    for code in [
        "local x = require { key = 1 }",
        "local x = require(a.b.c)",
        "local x = require(script:FindFirstChild(1))",
        "local x = require(script.Parent:GetService('X'))",
        "local x = require((not_script).Child)",
        "local x = require(script[1])",
        "local x = require(script.Parent[1])",
    ] {
        let (call, model) = call_and_model(code);
        assert_eq!(
            classify_require_call(&call, &model),
            RequireCall::NonLiteral,
            "`{code}`"
        );
    }

    for (key, segments) in [
        (
            "a",
            vec![
                InstanceSegment::Parent,
                InstanceSegment::Parent,
                InstanceSegment::Parent,
            ],
        ),
        ("", vec![InstanceSegment::Parent]),
        (
            "a",
            vec![
                InstanceSegment::Parent,
                InstanceSegment::Child("x".to_owned()),
                InstanceSegment::Parent,
            ],
        ),
        (
            "a/b/c/d",
            vec![InstanceSegment::Parent, InstanceSegment::Parent],
        ),
    ] {
        let _ = resolve_instance_path(key, &segments);
    }
}

/// The Roblox data-model roots are resolved through the semantic model: a local
/// that shadows `script` or `game` is never mistaken for the global, while a
/// read-only alias of the global still classifies.
#[test]
fn instance_roots_resolve_through_the_semantic_model() {
    use r4::modules::{classify_require_call, InstanceSegment, RequireCall};
    use r4::nodes::{Expression, FunctionCall, Prefix, Statement};

    fn require_call(code: &str) -> (FunctionCall, SemanticModel) {
        let (block, model) = analyze(code);
        for statement in block.iter_statements() {
            if let Statement::LocalAssign(assign) = statement {
                for value in assign.iter_values() {
                    if let Expression::Call(call) = value {
                        if matches!(
                            call.get_prefix(),
                            Prefix::Identifier(identifier) if identifier.get_name() == "require"
                        ) {
                            return ((**call).clone(), model);
                        }
                    }
                }
            }
        }
        panic!("no require call in `{code}`");
    }

    for code in [
        "local script = {}\nlocal x = require(script.Parent.Util)",
        "local game = {}\nlocal x = require(game:GetService(\"Players\"))",
        "local script = {}\nlocal x = require(script:FindFirstChild(\"Child\"))",
        "local script = {}\nlocal x = require(script:WaitForChild(\"Child\"))",
        "local script = {}\nlocal x = require(script.Parent[1])",
        "local game = nil\nlocal x = require(game:GetService(\"Players\"))",
    ] {
        let (call, model) = require_call(code);
        assert_eq!(
            classify_require_call(&call, &model),
            RequireCall::NonLiteral,
            "`{code}` shadowed a data-model root and must not classify as an instance require"
        );
    }

    // The genuine globals still classify.
    let (call, model) = require_call("local x = require(script.Parent.Util)");
    let RequireCall::Instance { segments } = classify_require_call(&call, &model) else {
        panic!("expected an instance path");
    };
    assert_eq!(
        segments,
        vec![
            InstanceSegment::Parent,
            InstanceSegment::Child("Util".to_owned())
        ]
    );

    let (call, model) = require_call("local x = require(game:GetService(\"Players\"))");
    let RequireCall::Instance { segments } = classify_require_call(&call, &model) else {
        panic!("expected a service path");
    };
    assert_eq!(
        segments,
        vec![InstanceSegment::Service("Players".to_owned())]
    );

    // A read-only alias of the global root still resolves to it.
    let (call, model) = require_call("local s = script\nlocal x = require(s.Parent.Util)");
    assert!(
        matches!(
            classify_require_call(&call, &model),
            RequireCall::Instance { .. }
        ),
        "an immutable alias of the global script must classify"
    );

    let (call, model) =
        require_call("local g = game\nlocal x = require(g:GetService(\"Players\"))");
    assert!(
        matches!(
            classify_require_call(&call, &model),
            RequireCall::Instance { .. }
        ),
        "an immutable alias of the global game must classify"
    );
}

#[test]
fn module_graph_accessors_have_fallible_variants() {
    use r4::semantic::{GlobalId, ModuleId};

    let (a_block, a_model) = analyze("return 1");
    let mut graph = MultiModuleModel::new();
    let a = graph.add_module("a", a_block, a_model).expect("module a");

    assert!(graph.try_module(ModuleId(9_999)).is_none());
    assert!(graph.try_global(GlobalId(9_999)).is_none());
    assert_eq!(
        graph.try_module(a).map(|module| module.key.as_str()),
        Some("a")
    );
    assert!(graph.try_module_mut(a).is_some());
}

fn scratch_directory(name: &str) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!(
        "r4-modules-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("the scratch directory is created");
    directory
}

fn filesystem_is_case_insensitive(root: &std::path::Path) -> bool {
    let probe = root.join("CaseProbe");
    std::fs::write(&probe, "probe").expect("case probe file");
    let alternate = root.join("caseprobe");
    let insensitive = alternate.is_file();
    let _ = std::fs::remove_file(probe);
    insensitive
}

#[cfg(unix)]
#[test]
fn filesystem_identity_deduplicates_symlink_aliases() {
    use r4::modules::{FileSystemModuleProvider, ModuleProvider};
    use std::os::unix::fs::symlink;

    let root = scratch_directory("symlink");
    std::fs::write(root.join("target.lua"), "return { value = 1 }").expect("target module");
    symlink("target.lua", root.join("alias.lua")).expect("module symlink");

    let provider = FileSystemModuleProvider::new(&root);
    let alias_key = provider
        .canonical_key("alias")
        .expect("the symlink has an identity");
    let target_key = provider
        .canonical_key("target")
        .expect("the target has an identity");
    assert_eq!(alias_key, target_key);

    let (block, model) =
        analyze("local a = require('./alias')\nlocal b = require('./target')\nreturn a, b");
    let resolved = ModuleResolver::new(&provider)
        .resolve(block, model, "main")
        .expect("resolution must succeed");
    assert_eq!(
        resolved.graph.iter_ids().count(),
        2,
        "the symlink and target must share one module"
    );
    assert_eq!(resolved.order.len(), 2, "the shared module is ordered once");
    let alias = symbol_named(&resolved.graph.module(resolved.root).model, "a");
    let target_alias = symbol_named(&resolved.graph.module(resolved.root).model, "b");
    let alias_target = resolved.graph.import_target(resolved.root, alias);
    let target_target = resolved.graph.import_target(resolved.root, target_alias);
    assert_eq!(alias_target, target_target);
    assert!(alias_target.is_some());

    let (mut block, model) =
        analyze("local a = require('./alias')\nlocal b = require('./target')\nreturn a, b");
    let bundled = bundle_modules(&mut block, &model, &provider).expect("bundling must succeed");
    assert_eq!(bundled, 1, "the shared module must be bundled once");
    let output = generate(&block);
    assert!(
        !output.contains("require("),
        "the shared module was not bundled:\n{output}"
    );
    Parser::default()
        .parse(&output)
        .unwrap_or_else(|error| panic!("bundled output does not parse: {error}\n{output}"));

    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn filesystem_identity_detects_cycles_through_symlinks() {
    use r4::modules::{FileSystemModuleProvider, ModuleProvider};
    use std::os::unix::fs::symlink;

    let root = scratch_directory("symlink-cycle");
    std::fs::write(
        root.join("target.lua"),
        "local self = require('./alias')\nreturn self",
    )
    .expect("target module");
    symlink("target.lua", root.join("alias.lua")).expect("module symlink");

    let provider = FileSystemModuleProvider::new(&root);
    assert_eq!(
        provider.canonical_key("alias"),
        provider.canonical_key("target")
    );
    let (block, model) = analyze("return require('./target')");
    let error = ModuleResolver::new(&provider)
        .resolve(block, model, "main")
        .expect_err("the alias cycle must be detected");
    assert!(
        matches!(error, ResolveError::CyclicRequire { ref path } if path.ends_with("target.lua")),
        "unexpected error: {error}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn filesystem_identity_deduplicates_case_aliases_when_the_filesystem_does() {
    use r4::modules::{FileSystemModuleProvider, ModuleProvider};

    let root = scratch_directory("case");
    std::fs::create_dir_all(root.join("Shared")).expect("module directory");
    std::fs::write(root.join("Shared/Remote.lua"), "return { value = 2 }").expect("module file");
    if !filesystem_is_case_insensitive(&root) {
        std::fs::write(root.join("Shared/remote.lua"), "return { value = 3 }")
            .expect("case-distinct module file");
        let provider = FileSystemModuleProvider::new(&root);
        assert_ne!(
            provider.canonical_key("Shared/Remote"),
            provider.canonical_key("Shared/remote"),
            "case-distinct files must keep distinct identities"
        );
        let (block, model) = analyze(
            "local a = require('./Shared/Remote')\nlocal b = require('./Shared/remote')\nreturn a, b",
        );
        let resolved = ModuleResolver::new(&provider)
            .resolve(block, model, "main")
            .expect("resolution must succeed");
        assert_eq!(
            resolved.graph.iter_ids().count(),
            3,
            "case-distinct files must stay distinct modules"
        );
        let _ = std::fs::remove_dir_all(&root);
        return;
    }

    let provider = FileSystemModuleProvider::new(&root);
    assert_eq!(
        provider.canonical_key("Shared/Remote"),
        provider.canonical_key("shared/remote")
    );

    let (block, model) = analyze(
        "local a = require('./Shared/Remote')\nlocal b = require('./shared/remote')\nreturn a, b",
    );
    let resolved = ModuleResolver::new(&provider)
        .resolve(block, model, "main")
        .expect("resolution must succeed");
    assert_eq!(
        resolved.graph.iter_ids().count(),
        2,
        "case aliases must share one module"
    );
    assert_eq!(resolved.order.len(), 2, "the shared module is ordered once");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn memory_provider_keeps_exact_identity_by_default() {
    use r4::modules::{MemoryModuleProvider, ModuleProvider};

    let mut provider = MemoryModuleProvider::new();
    provider.insert("Remote", "return 1");
    assert_eq!(provider.canonical_key("Remote"), None);
}

#[test]
fn bundling_renames_module_types_inside_instantiation_packs() {
    let mut provider = MemoryModuleProvider::new();
    provider.insert("a", "export type Point = number\nreturn 1");

    let (mut block, model) =
        analyze("local a = require('./a')\nlocal g = foo<<(a.Point, number)>>\nreturn g");
    bundle_modules(&mut block, &model, &provider).expect("bundling must succeed");

    let output = generate(&block);
    assert!(
        output.contains("__R4_TYPE_Point"),
        "the type inside the pack was not retargeted: {output}"
    );
    assert!(output.contains("<<("), "{output}");
    let reparsed = Parser::default()
        .parse(&output)
        .unwrap_or_else(|error| panic!("bundled output does not parse: {error}\n{output}"));
    SemanticAnalyzer::new()
        .strict_types()
        .analyze(&reparsed)
        .unwrap_or_else(|error| panic!("bundled type pack does not analyze: {error}\n{output}"));
}

fn write_lua(root: &std::path::Path, relative: &str, source: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("module parent directory");
    }
    std::fs::write(path, source).expect("module source");
}

#[test]
fn filesystem_module_keys_keep_flat_script_instance_paths_logical() {
    use r4::modules::FileSystemModuleProvider;

    let root = scratch_directory("flat-script");
    write_lua(
        &root,
        "pkg/mod.lua",
        "local child = require(script.child)\nlocal sibling = require(script.Parent.sibling)\nreturn child + sibling",
    );
    write_lua(&root, "pkg/mod/child.lua", "return 1");
    write_lua(&root, "pkg/sibling.lua", "return 2");

    let provider = FileSystemModuleProvider::new(&root);
    let (block, model) = analyze("return require('./pkg/mod')");
    let resolved = ModuleResolver::new(&provider)
        .resolve(block, model, "main")
        .expect("flat script-relative requires must resolve");
    for key in ["pkg/mod", "pkg/mod/child", "pkg/sibling"] {
        assert!(
            resolved.graph.module_by_key(key).is_some(),
            "module key `{key}` is missing: {:?}",
            resolved
                .graph
                .iter_ids()
                .map(|id| resolved.graph.module(id).key.clone())
                .collect::<Vec<_>>()
        );
    }
    assert_eq!(resolved.graph.iter_ids().count(), 4);

    let (mut block, model) = analyze("return require('./pkg/mod')");
    let bundled = bundle_modules(&mut block, &model, &provider).expect("flat modules must bundle");
    assert_eq!(bundled, 3);
    let output = generate(&block);
    assert!(!output.contains("require("), "{output}");
    Parser::default()
        .parse(&output)
        .unwrap_or_else(|error| panic!("bundled flat output does not parse: {error}"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn filesystem_module_keys_keep_init_module_script_instance_paths_logical() {
    use r4::modules::FileSystemModuleProvider;

    let root = scratch_directory("init-script");
    write_lua(
        &root,
        "pkg/mod/init.lua",
        "local child = require(script.child)\nlocal sibling = require(script.Parent.sibling)\nreturn child + sibling",
    );
    write_lua(&root, "pkg/mod/child.lua", "return 1");
    write_lua(&root, "pkg/sibling.lua", "return 2");

    let provider = FileSystemModuleProvider::new(&root);
    let (block, model) = analyze("return require('./pkg/mod')");
    let resolved = ModuleResolver::new(&provider)
        .resolve(block, model, "main")
        .expect("folder-module script-relative requires must resolve");
    for key in ["pkg/mod", "pkg/mod/child", "pkg/sibling"] {
        assert!(
            resolved.graph.module_by_key(key).is_some(),
            "module key `{key}` is missing"
        );
    }
    assert_eq!(resolved.graph.iter_ids().count(), 4);
    assert!(resolved.graph.module_by_key("pkg/mod/init").is_none());
    assert!(resolved.graph.module_by_key("pkg/mod/init.lua").is_none());

    let (mut block, model) = analyze("return require('./pkg/mod')");
    let bundled =
        bundle_modules(&mut block, &model, &provider).expect("folder modules must bundle");
    assert_eq!(bundled, 3);
    let output = generate(&block);
    assert!(!output.contains("require("), "{output}");
    Parser::default()
        .parse(&output)
        .unwrap_or_else(|error| panic!("bundled folder output does not parse: {error}"));

    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn filesystem_module_keys_use_the_symlink_target_logical_path() {
    use r4::modules::FileSystemModuleProvider;
    use std::os::unix::fs::symlink;

    let root = scratch_directory("symlink-logical");
    write_lua(
        &root,
        "real/target.lua",
        "return require('./sib') + require(script.child) + require(script.Parent.sibling)",
    );
    write_lua(&root, "real/sib.lua", "return 1");
    write_lua(&root, "real/target/child.lua", "return 2");
    write_lua(&root, "real/sibling.lua", "return 4");
    std::fs::create_dir_all(root.join("links")).expect("links directory");
    symlink("../real/target.lua", root.join("links/alias.lua")).expect("module symlink");

    let provider = FileSystemModuleProvider::new(&root);
    let (block, model) = analyze("return require('./links/alias')");
    let resolved = ModuleResolver::new(&provider)
        .resolve(block, model, "main")
        .expect("symlink target requires must resolve");
    for key in [
        "real/target",
        "real/sib",
        "real/target/child",
        "real/sibling",
    ] {
        assert!(
            resolved.graph.module_by_key(key).is_some(),
            "module key `{key}` is missing"
        );
    }
    assert!(resolved.graph.module_by_key("links/alias").is_none());
    assert_eq!(resolved.graph.iter_ids().count(), 5);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn filesystem_case_probe_walks_parent_components_for_extensionless_files() {
    use r4::modules::{FileSystemModuleProvider, ModuleProvider};

    let root = scratch_directory("extensionless-case");
    write_lua(&root, "Sub/123", "return 1");

    let provider = FileSystemModuleProvider::with_extension(&root, "");
    let upper = provider
        .canonical_key("Sub/123")
        .expect("the extensionless module has an identity");
    if filesystem_is_case_insensitive(&root) {
        assert_eq!(
            upper,
            provider
                .canonical_key("sub/123")
                .expect("the case alias has an identity")
        );
        assert_eq!(upper, "sub/123");
        assert_eq!(provider.module_key("Sub/123").as_deref(), Some("sub/123"));
    } else {
        write_lua(&root, "sub/123", "return 2");
        let lower = provider
            .canonical_key("sub/123")
            .expect("the distinct extensionless module has an identity");
        assert_ne!(upper, lower);
        assert_ne!(
            provider.module_key("Sub/123"),
            provider.module_key("sub/123")
        );
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn require_naming_path_covers_public_shapes() {
    use r4::modules::require_naming_path;

    for (code, expected) in [
        ("local x = require(\"a.b\")", naming_path(&["a", "b"])),
        (
            "local x = require(\"telescope.builtin\")",
            naming_path(&["telescope", "builtin"]),
        ),
        (
            "local x = require(\"cjson.safe\")",
            naming_path(&["cjson", "safe"]),
        ),
        (
            "local x = require(\"./foo.bar\")",
            naming_path(&[".", "foo", "bar"]),
        ),
        (
            "local x = require \"./utils/math_helpers\"",
            naming_path(&[".", "utils", "math_helpers"]),
        ),
        (
            "local x = require(\"@self/Modules/Registry\")",
            naming_path(&["@self", "Modules", "Registry"]),
        ),
        (
            "local x = require(script.Parent.InventoryManager)",
            naming_path(&["script", "Parent", "InventoryManager"]),
        ),
        (
            "local x = require((script).Parent[\"Child\"]:FindFirstChild(\"Leaf\", 5))",
            naming_path(&["script", "Parent", "Child", "Leaf"]),
        ),
        (
            "local x = require(game:GetService(\"ReplicatedStorage\").Shared.Config)",
            naming_path(&["game", "ReplicatedStorage", "Shared", "Config"]),
        ),
        (
            "local x = require(game:FindService(\"Players\").LocalPlayer)",
            naming_path(&["game", "Players", "LocalPlayer"]),
        ),
        (
            "local x = require(game.ReplicatedStorage[\"Shared\"])",
            naming_path(&["game", "ReplicatedStorage", "Shared"]),
        ),
        (
            "local x = require(game[\"Workspace\"].Child)",
            naming_path(&["game", "Workspace", "Child"]),
        ),
        (
            "local x = require(script:WaitForChild(\"Util\", 5))",
            naming_path(&["script", "Util"]),
        ),
        (
            "local x = require(script:FindFirstAncestor(\"Modules\", true))",
            naming_path(&["script", "Modules"]),
        ),
        (
            "local x = require(script:FindFirstChild \"Leaf\")",
            naming_path(&["script", "Leaf"]),
        ),
        (
            "local x = require(script.Parent.Parent)",
            naming_path(&["script", "Parent", "Parent"]),
        ),
    ] {
        let (_, call, model) = analyzed_require_call(code);
        assert_eq!(
            require_naming_path(&call, &model),
            Some(expected),
            "`{code}`"
        );
    }

    for root in [
        "script",
        "ReplicatedStorage",
        "ReplicatedFirst",
        "ServerStorage",
        "ServerScriptService",
        "StarterPlayer",
        "workspace",
    ] {
        let code = format!("local x = require({root}.Child)");
        let (_, call, model) = analyzed_require_call(&code);
        assert_eq!(
            require_naming_path(&call, &model),
            Some(naming_path(&[root, "Child"])),
            "`{code}`"
        );
    }

    for code in [
        "local require = function(path) return path end\nlocal x = require(script.Parent.Util)",
        "local obj = {}\nlocal x = obj:require(\"x\")",
        "local script = {}\nlocal x = require(script.Parent.Util)",
        "local game = {}\nlocal x = require(game:GetService(\"Players\"))",
        "local ReplicatedStorage = {}\nlocal x = require(ReplicatedStorage.Shared)",
        "local x = require(script[child])",
        "local x = require(script.Parent[1])",
        "local x = require(script:FindFirstChild(1))",
        "local x = require(script:FindFirstChild())",
        "local x = require(script:FindFirstChild('\\255'))",
        "local x = require(script:Unknown(\"X\"))",
        "local x = require(game:GetService(variable))",
        "local x = require(game:GetService(\"X\", 5))",
        "local x = require(script:GetService(\"X\"))",
        "local x = require(script.Parent:GetService(\"X\"))",
        "local x = require(not_script.Child)",
        "local x = require(function() end)",
        "local x = require(script:FindFirstAncestor(1))",
        "local x = require '\\255'",
        "local x = require(\"a\", \"b\")",
        "local x = require({})",
    ] {
        let (_, call, model) = analyzed_require_call(code);
        assert_eq!(require_naming_path(&call, &model), None, "`{code}`");
    }
}

#[test]
fn require_naming_aliases_and_strictness_are_preserved() {
    use r4::modules::{
        classify_require_call, require_naming_aliases, require_naming_path,
        require_naming_path_in_block, require_naming_path_with_aliases, RequireCall,
    };

    let code = "local packages = ReplicatedStorage.Packages\nlocal modules = packages.Modules\nlocal x = require(modules.Registry)";
    let (block, call, model) = analyzed_require_call(code);
    let aliases = require_naming_aliases(&block, &model);
    let expected = naming_path(&["ReplicatedStorage", "Packages", "Modules", "Registry"]);
    assert_eq!(
        require_naming_path_with_aliases(&call, &model, &aliases),
        Some(expected.clone())
    );
    assert_eq!(
        require_naming_path_in_block(&call, &block, &model),
        Some(expected)
    );
    assert_eq!(require_naming_path(&call, &model), None);

    let code =
        "local game_root = game\nlocal x = require(game_root:GetService(\"Players\").LocalPlayer)";
    let (block, call, model) = analyzed_require_call(code);
    let aliases = require_naming_aliases(&block, &model);
    assert_eq!(
        require_naming_path_with_aliases(&call, &model, &aliases),
        Some(naming_path(&["game", "Players", "LocalPlayer"]))
    );

    let code = "local pkg = ReplicatedStorage\npkg = other\nlocal x = require(pkg.Foo)";
    let (block, call, model) = analyzed_require_call(code);
    let aliases = require_naming_aliases(&block, &model);
    assert!(aliases.is_empty(), "a written alias is not immutable");
    assert_eq!(
        require_naming_path_with_aliases(&call, &model, &aliases),
        None
    );

    let (_, call, model) = analyzed_require_call("local x = require(ReplicatedStorage.Shared)");
    assert_eq!(
        classify_require_call(&call, &model),
        RequireCall::NonLiteral,
        "classify_require_call must stay strict"
    );
    assert_eq!(
        require_naming_path(&call, &model),
        Some(naming_path(&["ReplicatedStorage", "Shared"]))
    );

    for code in [
        "local x = require(game:FindService(\"Players\"))",
        "local x = require(game.ReplicatedStorage)",
        "local x = require(script:FindFirstAncestor(\"Util\"))",
        "local x = require(script:FindFirstChild(\"Util\", 5))",
    ] {
        let (_, call, model) = analyzed_require_call(code);
        assert_eq!(
            classify_require_call(&call, &model),
            RequireCall::NonLiteral,
            "`{code}` must not change strict classification"
        );
    }
}

#[test]
fn require_naming_path_discards_empty_string_segments() {
    use r4::modules::require_naming_path;

    for (code, expected) in [
        ("local x = require(\"a//b/\")", naming_path(&["a", "b"])),
        (
            "local x = require(\"//utils//math_helpers//\")",
            naming_path(&["utils", "math_helpers"]),
        ),
        (
            "local x = require(\"./utils/math_helpers\")",
            naming_path(&[".", "utils", "math_helpers"]),
        ),
    ] {
        let (_, call, model) = analyzed_require_call(code);
        assert_eq!(
            require_naming_path(&call, &model),
            Some(expected),
            "`{code}`"
        );
    }

    for code in [
        "local x = require(\"\")",
        "local x = require(\"/\")",
        "local x = require(\"///\")",
    ] {
        let (_, call, model) = analyzed_require_call(code);
        assert_eq!(require_naming_path(&call, &model), None, "`{code}`");
    }
}

#[test]
fn require_naming_path_accepts_service_string_calls_only_in_naming_mode() {
    use r4::modules::{classify_require_call, require_naming_path, RequireCall};

    for (code, expected) in [
        (
            "local x = require(game:GetService \"Players\")",
            naming_path(&["game", "Players"]),
        ),
        (
            "local x = require(game:FindService \"Players\")",
            naming_path(&["game", "Players"]),
        ),
        (
            "local g = game\nlocal x = require(g:GetService \"Players\")",
            naming_path(&["game", "Players"]),
        ),
    ] {
        let (_, call, model) = analyzed_require_call(code);
        assert_eq!(
            require_naming_path(&call, &model),
            Some(expected),
            "`{code}`"
        );
    }

    for code in [
        "local x = require(game:GetService(\"Players\", 5))",
        "local x = require(game:FindService(\"Players\", 5))",
        "local x = require(game:GetService(variable))",
    ] {
        let (_, call, model) = analyzed_require_call(code);
        assert_eq!(require_naming_path(&call, &model), None, "`{code}`");
    }

    let (_, call, model) = analyzed_require_call("local x = require(game:GetService \"Players\")");
    assert_eq!(
        classify_require_call(&call, &model),
        RequireCall::NonLiteral,
        "strict classification must keep rejecting service string-call syntax"
    );
}

#[test]
fn require_naming_aliases_preserve_parent_and_service_steps() {
    use r4::modules::{
        require_naming_aliases, require_naming_path_with_aliases, RequireNamingAliases,
    };

    let empty = RequireNamingAliases::default();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    let mut previous: Option<RequireNamingAliases> = None;

    for (code, expected) in [
        (
            "local s = script.Parent\nlocal child = s\nlocal x = require(child.Util)",
            naming_path(&["script", "Parent", "Util"]),
        ),
        (
            "local svc = game:GetService(\"Players\")\nlocal players = svc\nlocal x = require(players.LocalPlayer)",
            naming_path(&["game", "Players", "LocalPlayer"]),
        ),
    ] {
        let (block, call, model) = analyzed_require_call(code);
        let aliases = require_naming_aliases(&block, &model);
        assert_eq!(aliases.len(), 2);
        assert!(!aliases.is_empty());

        let cloned = aliases.clone();
        assert_eq!(cloned.len(), aliases.len());
        assert_eq!(cloned, aliases);
        assert_ne!(aliases, empty);
        if let Some(previous) = previous.as_ref() {
            assert_ne!(&aliases, previous);
        }
        assert!(!format!("{aliases:?}").is_empty());

        assert_eq!(
            require_naming_path_with_aliases(&call, &model, &aliases),
            Some(expected),
            "`{code}`"
        );
        previous = Some(cloned);
    }
}
