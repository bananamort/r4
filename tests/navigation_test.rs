//! Tests for position-to-node navigation.

use std::collections::HashSet;

use r4::generator::{LuaGenerator, ReadableLuaGenerator};
use r4::navigation::{NavigationError, NodeKind, SyntaxIndex};
use r4::rules::rename::variables::rename_symbol;
use r4::semantic::{SemanticAnalyzer, SemanticModel, SymbolId, SymbolKind};
use r4::Parser;

const CODE: &str = "local value = compute(input)\nreturn value + 1\n";

fn analyzed_index(code: &str) -> (SyntaxIndex, r4::nodes::Block) {
    let (index, block, _) = analyzed_index_with_model(code);
    (index, block)
}

fn analyzed_index_with_model(code: &str) -> (SyntaxIndex, r4::nodes::Block, SemanticModel) {
    analyzed_index_in_dialect(code, false)
}

fn analyzed_index_in_dialect(
    code: &str,
    luau: bool,
) -> (SyntaxIndex, r4::nodes::Block, SemanticModel) {
    let parser = Parser::default().preserve_tokens();
    let block = if luau {
        parser.luau().parse(code)
    } else {
        parser.parse(code)
    }
    .expect("valid code");
    let model = SemanticAnalyzer::new()
        .analyze(&block)
        .expect("analysis succeeds");
    let index = SyntaxIndex::build(&block).expect("the index builds");
    (index, block, model)
}

fn bound_symbol(index: &SyntaxIndex, offset: usize) -> (SymbolId, r4::nodes::BindingId) {
    let entry = index
        .identifier_at(offset)
        .unwrap_or_else(|| panic!("an identifier at offset {offset}"));
    let binding = entry.binding.expect("the identifier has a binding");
    assert!(binding.is_symbol(), "the binding is a runtime symbol");
    (SymbolId(binding.index()), binding)
}

fn assert_unique_identifiers(index: &SyntaxIndex) {
    let mut seen = HashSet::new();
    for entry in index
        .iter()
        .filter(|entry| entry.kind == NodeKind::Identifier)
    {
        assert!(
            seen.insert((entry.span.start, entry.span.end, entry.binding)),
            "duplicate identifier entry at {:?}",
            entry.span
        );
    }
}

fn generate(block: &r4::nodes::Block) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

#[test]
fn finds_the_identifier_at_an_offset() {
    let (index, _block) = analyzed_index(CODE);

    for name in ["value", "compute", "input"] {
        let offset = CODE.find(name).expect("the name is present");
        let entry = index
            .identifier_at(offset)
            .unwrap_or_else(|| panic!("an identifier at `{name}` offset"));
        assert_eq!(entry.kind, NodeKind::Identifier);
        assert!(entry.binding.is_some(), "{name} is bound");
    }
}

#[test]
fn node_at_prefers_the_smallest_span() {
    let (index, _block) = analyzed_index(CODE);
    let offset = CODE.find("input").expect("input is present");

    let id = index.node_at(offset).expect("a node covers the offset");
    let entry = index.entry(id).expect("the node exists");
    assert_eq!(entry.kind, NodeKind::Identifier);
    assert_eq!(index.kind(id), Some(NodeKind::Identifier));

    let span = index.span(id).expect("the node has a span");
    assert_eq!(span.start, offset);
    assert!(span.end > span.start);
}

#[test]
fn ancestors_are_enclosing_nodes() {
    let (index, _block) = analyzed_index(CODE);
    let offset = CODE.find("input").expect("input is present");
    let id = index.node_at(offset).expect("a node");

    let ancestors = index.ancestors(id);
    assert!(!ancestors.is_empty());
    let kinds: Vec<NodeKind> = ancestors
        .iter()
        .filter_map(|ancestor| index.kind(*ancestor))
        .collect();
    assert!(kinds.contains(&NodeKind::Statement), "{kinds:?}");
    assert!(kinds.contains(&NodeKind::Block), "{kinds:?}");
    // Ancestors strictly contain the node.
    let span = index.span(id).unwrap();
    for ancestor in ancestors {
        let ancestor_span = index.span(ancestor).unwrap();
        assert!(ancestor_span.start <= span.start && ancestor_span.end >= span.end);
        assert!(ancestor_span.len() > span.len());
    }
}

#[test]
fn rejects_tokenless_trees() {
    let block = Parser::default().parse(CODE).expect("valid code");
    SemanticAnalyzer::new().analyze(&block).expect("analysis");
    assert_eq!(
        SyntaxIndex::build(&block).expect_err("tokens are required"),
        NavigationError::MissingTokens
    );
    assert_eq!(
        NavigationError::MissingTokens.code(),
        "navigation/missing-tokens"
    );
}

#[test]
fn rejects_unanalyzed_trees() {
    let block = Parser::default()
        .preserve_tokens()
        .parse(CODE)
        .expect("valid code");
    assert_eq!(
        SyntaxIndex::build(&block).expect_err("analysis is required"),
        NavigationError::UnanalyzedBlock
    );
}

#[test]
fn index_accessors_and_error_rendering() {
    use r4::navigation::NodeId;

    let (index, _block) = analyzed_index(CODE);
    assert!(!index.is_empty());
    assert!(index.len() > 1);
    assert_eq!(index.iter().count(), index.len());

    let offset = CODE.find("value").expect("value is present");
    let id = index.node_at(offset).expect("a node");
    assert_eq!(
        index.entry(id).and_then(|entry| entry.binding),
        index.binding(id)
    );
    assert!(index.binding(id).is_some());

    assert!(index.entry(NodeId(9999)).is_none());
    assert!(index.binding(NodeId(9999)).is_none());

    for error in [
        NavigationError::MissingTokens,
        NavigationError::UnanalyzedBlock,
    ] {
        assert!(!error.to_string().is_empty());
        assert!(error.code().starts_with("navigation/"));
    }
}

#[test]
fn indexes_function_expression_parameters() {
    let code = "local f = function(x) return x end\nreturn f";
    let (index, mut block, model) = analyzed_index_with_model(code);
    assert_unique_identifiers(&index);

    let offset = code.find('x').expect("the parameter is present");
    let (symbol, binding) = bound_symbol(&index, offset);
    assert_eq!(model.symbol(symbol).kind, SymbolKind::Parameter);
    assert_eq!(index.binding(index.node_at(offset).unwrap()), Some(binding));

    rename_symbol(&mut block, &model, symbol, "value").expect("the parameter rename succeeds");
    let output = generate(&block);
    assert!(output.contains("function(value)"), "{output}");
    assert!(output.contains("return value"), "{output}");
}

#[test]
fn indexes_type_function_parameters() {
    let code = "type function pick(value)\n    return value\nend\nreturn 1";
    let (index, mut block, model) = analyzed_index_in_dialect(code, true);
    assert_unique_identifiers(&index);

    let offset = code.find("value").expect("the parameter is present");
    let (symbol, _) = bound_symbol(&index, offset);
    assert_eq!(model.symbol(symbol).kind, SymbolKind::Parameter);

    rename_symbol(&mut block, &model, symbol, "chosen").expect("the parameter rename succeeds");
    let output = generate(&block);
    assert!(output.contains("type function pick(chosen)"), "{output}");
    assert!(output.contains("return chosen"), "{output}");
}

#[test]
fn indexes_type_field_namespaces() {
    let code = "local M = {}\nlocal value: M.Player = nil\nreturn M, value";
    let (index, mut block, model) = analyzed_index_in_dialect(code, true);
    assert_unique_identifiers(&index);

    let offset = code.find("M.Player").expect("the namespace is present");
    let (symbol, _) = bound_symbol(&index, offset);
    assert_eq!(model.symbol(symbol).kind, SymbolKind::Local);
    assert_eq!(model.symbol(symbol).name, "M");

    rename_symbol(&mut block, &model, symbol, "Namespace").expect("the namespace rename succeeds");
    let output = generate(&block);
    assert!(output.contains("Namespace.Player"), "{output}");
    assert!(!output.contains("M.Player"), "{output}");
}
