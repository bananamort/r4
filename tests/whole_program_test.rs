//! Tests for the derived whole-program index.

use r4::rules::NameGenerator;
use r4::semantic::MultiModuleModel;
use r4::Parser;

fn add_module(graph: &mut MultiModuleModel, key: &str, code: &str) {
    let (block, model) = Parser::default()
        .parse_analyzed(code)
        .expect("the test module analyzes");
    graph
        .add_module(key.to_owned(), block, model)
        .expect("the interface is valid");
}

fn add_lua52_module(graph: &mut MultiModuleModel, key: &str, code: &str) {
    let (block, model) = Parser::default()
        .lua52()
        .parse_analyzed(code)
        .expect("the Lua 5.2 test module analyzes");
    graph
        .add_module(key.to_owned(), block, model)
        .expect("the interface is valid");
}

#[test]
fn name_generator_reserves_every_module() {
    let mut graph = MultiModuleModel::new();
    add_module(
        &mut graph,
        "root",
        "local root_only = 1\ntype RootType = number\nreturn root_only",
    );
    add_module(
        &mut graph,
        "a",
        "local shared_local = 1\nlocal root_only = 2\ntype SharedType = number\nlocal value = external_global\nreturn shared_local + root_only + value",
    );
    add_lua52_module(
        &mut graph,
        "labels",
        "::only_label::\ngoto only_label\nreturn 0",
    );

    let generator = NameGenerator::for_whole_program(&graph);

    // Every symbol, type alias and label from every module is reserved, not
    // just the root module's.
    for module in graph.iter_ids() {
        let model = &graph.module(module).model;
        for symbol in &model.symbols {
            assert!(
                generator.is_reserved(&symbol.name),
                "symbol `{}` of module `{}` is not reserved",
                symbol.name,
                graph.module(module).key
            );
        }
        for type_symbol in &model.types {
            assert!(
                generator.is_reserved(&type_symbol.name),
                "type `{}` of module `{}` is not reserved",
                type_symbol.name,
                graph.module(module).key
            );
        }
        for label in &model.labels {
            assert!(
                generator.is_reserved(&label.name),
                "label `{}` of module `{}` is not reserved",
                label.name,
                graph.module(module).key
            );
        }
    }
    assert!(generator.is_reserved("external_global"));
    assert!(generator.is_reserved("_ENV"));
    assert!(
        !generator.is_reserved("print"),
        "an unreferenced host global must not be reserved"
    );
    assert!(
        !generator.is_reserved("game"),
        "an unreferenced Roblox global must not be reserved"
    );
    assert!(
        !generator.is_reserved("math"),
        "an unreferenced host global must not be reserved"
    );

    // `NameGenerator::new` keeps its single-model behavior: names that only
    // exist in another module are not reserved by it.
    let root = graph.module_by_key("root").expect("the root module");
    let root_only = NameGenerator::new(&graph.module(root).model);
    for name in [
        "shared_local",
        "SharedType",
        "external_global",
        "only_label",
    ] {
        assert!(
            !root_only.is_reserved(name),
            "`{name}` must only be reserved by the whole-program generator"
        );
    }

    let mut reserved: Vec<String> = Vec::new();
    for module in graph.iter_ids() {
        let model = &graph.module(module).model;
        reserved.extend(model.symbols.iter().map(|symbol| symbol.name.clone()));
        reserved.extend(model.types.iter().map(|symbol| symbol.name.clone()));
        reserved.extend(model.labels.iter().map(|label| label.name.clone()));
    }

    let mut generator = NameGenerator::for_whole_program(&graph);
    for _ in 0..128 {
        let name = generator.generate();
        assert!(
            !reserved.contains(&name),
            "generated `{name}` collides with a whole-program name"
        );
    }
    for prefix in ["shared_local", "SharedType", "only_label"] {
        let fresh = generator
            .generate_with_prefix(prefix)
            .expect("the reserved prefix is a valid identifier");
        assert_ne!(fresh, prefix, "unexpected reuse of `{prefix}`");
    }
}

#[test]
fn dense_rank_space_covers_globals_and_locals() {
    let mut graph = MultiModuleModel::new();
    add_module(&mut graph, "a", "local x = 1\nprint(x)\nreturn x");
    add_module(&mut graph, "b", "local y = 2\nprint(y)\nreturn y");

    let index = graph.whole_program_index();

    // One canonical global (`print`) shared by both modules.
    assert_eq!(index.global_count(), 1);
    let print = graph.global_symbol("print").expect("print is global");
    assert_eq!(index.global_rank(print), 0);
    assert_eq!(index.global_uses(print).len(), 2);

    // Two module-local symbols, one per module.
    assert_eq!(index.local_count(), 2);
    assert_eq!(index.dense_len(), 3);

    // A whole-program bitset indexed by dense rank: canonical globals first,
    // then module-local symbols.
    let mut live = vec![false; index.dense_len()];
    live[index.global_rank(print) as usize] = true;
    let globals = index.global_count() as u32;
    for rank in 0..index.local_count() as u32 {
        let local = index.local(rank).expect("rank is dense");
        assert_eq!(index.dense_rank(local), Some(rank + globals));
        live[(rank + globals) as usize] = true;
    }
    assert!(live.iter().all(|value| *value));
}

#[test]
fn global_uses_distinguish_globals_from_locals() {
    let mut graph = MultiModuleModel::new();
    add_module(
        &mut graph,
        "a",
        "local shadow = 1\nlocal other = shadow\nreturn other",
    );

    let index = graph.whole_program_index();
    let shadow = index
        .locals()
        .iter()
        .copied()
        .find(|qualified| index.symbol(&graph, *qualified).name == "shadow")
        .expect("shadow is a local");

    assert!(!index.is_global(shadow));
    assert_eq!(index.global_of(shadow), None);
    assert_eq!(
        index.dense_rank(shadow),
        index
            .local_rank(shadow)
            .map(|rank| rank + index.global_count() as u32)
    );
}

#[test]
fn index_is_a_read_only_derivation() {
    let mut graph = MultiModuleModel::new();
    add_module(&mut graph, "a", "local x = 1\nreturn x");

    let index = graph.whole_program_index();
    assert_eq!(index.local_count(), 1);
    // The index borrows nothing from the graph: dropping it leaves every
    // per-module query working unchanged.
    drop(index);

    let module = graph.module_by_key("a").expect("module a");
    let model = &graph.module(module).model;
    assert!(model
        .symbols
        .iter()
        .any(|symbol| symbol.name == "x" && !model.is_unused(symbol.id)));
}
