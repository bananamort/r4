//! Strict, model-first fresh identifier allocation.

use std::collections::HashSet;
use std::fmt;

use crate::nodes::is_valid_binding_identifier;
use crate::semantic::{MultiModuleModel, SemanticModel};
use crate::utils::Permutator;

use super::globals::ENVIRONMENT_NAME;

type CharPermutator = Permutator<std::str::Chars<'static>>;

fn identifier_permutator() -> CharPermutator {
    Permutator::new("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_0123456789".chars())
}

/// An error produced by [`NameGenerator::generate_with_prefix`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameGeneratorError {
    prefix: String,
}

impl NameGeneratorError {
    /// Returns the prefix that cannot form a binding identifier.
    #[inline]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// Returns the stable code of this error.
    pub fn code(&self) -> &'static str {
        "name-generator/invalid-prefix"
    }
}

impl fmt::Display for NameGeneratorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "prefix `{}` cannot form a valid Lua binding identifier",
            self.prefix
        )
    }
}

impl std::error::Error for NameGeneratorError {}

/// Allocates identifiers that are guaranteed to be unused by the analyzed
/// program.
///
/// The generator reserves, by construction:
///
/// * every symbol name in the [`SemanticModel`], which is a superset of the
///   identifiers visible in any single scope;
/// * for [`NameGenerator::for_whole_program`], every canonical global,
///   module-local symbol, type alias and goto label in the module graph;
/// * the Lua 5.2+ lexical environment name `_ENV`;
/// * every invalid binding name, including Lua keywords and the Luau
///   contextual keywords in `BINDING_KEYWORDS`;
/// * every identifier it has already generated.
///
/// [`NameGenerator::is_reserved`] reports both explicit reservations and names
/// that can never be generated because they cannot form a binding. Consequently
/// a generated name cannot capture or be captured by any binding that exists in
/// the analyzed tree. Host globals that the tree does not reference are
/// deliberately not reserved: only globals actually used by the program are
/// present in the model or whole-program index. Passes that insert new global
/// references must arrange their own conflict proof.
#[derive(Debug)]
pub struct NameGenerator {
    reserved: HashSet<String>,
    permutator: CharPermutator,
}

impl NameGenerator {
    /// Builds a generator reserved against every model symbol, type symbol,
    /// label and the lexical environment name.
    pub fn new(model: &SemanticModel) -> Self {
        let mut reserved: HashSet<String> = model
            .symbols
            .iter()
            .map(|symbol| symbol.name.clone())
            .collect();
        reserved.extend(model.types.iter().map(|symbol| symbol.name.clone()));
        reserved.extend(model.labels.iter().map(|label| label.name.clone()));
        Self::with_environment(reserved)
    }

    /// Builds a generator reserved against every module of `graph`.
    ///
    /// This is the multi-module counterpart of [`Self::new`]. It reserves every
    /// canonical global, every module-local symbol, every type alias and every
    /// goto label from the graph's
    /// [`WholeProgramIndex`](crate::semantic::WholeProgramIndex), plus `_ENV`.
    /// A bundler uses it so a name minted while inlining several modules cannot
    /// capture a binding in any of them. Globals are only reserved, never
    /// renamed.
    pub fn for_whole_program(graph: &MultiModuleModel) -> Self {
        let index = graph.whole_program_index();

        let mut reserved: HashSet<String> = HashSet::new();
        for global in index.globals() {
            reserved.insert(global.name.clone());
        }
        for symbol in index.locals() {
            reserved.insert(index.symbol(graph, *symbol).name.clone());
        }
        for r#type in index.types() {
            reserved.insert(index.type_symbol(graph, *r#type).name.clone());
        }
        for label in index.labels() {
            reserved.insert(index.goto_label(graph, *label).name.clone());
        }

        Self::with_environment(reserved)
    }

    fn with_environment(mut reserved: HashSet<String>) -> Self {
        reserved.insert(ENVIRONMENT_NAME.to_owned());

        Self {
            reserved,
            permutator: identifier_permutator(),
        }
    }

    /// Returns whether this generator can ever produce `name`.
    ///
    /// A name is unavailable when it is already reserved or when it is not a
    /// valid binding identifier (a Lua keyword, a contextual binding keyword,
    /// an empty string, ...). `_ENV` is unavailable because it is explicitly
    /// reserved.
    pub fn is_reserved(&self, name: &str) -> bool {
        !is_valid_binding_identifier(name) || self.reserved.contains(name)
    }

    /// Reserves an additional name so it can never be generated.
    ///
    /// Use this for names discovered after construction; the constructors
    /// already reserve every analyzed symbol, type, label and `_ENV`.
    pub fn reserve(&mut self, name: impl Into<String>) {
        self.reserved.insert(name.into());
    }

    /// Returns a fresh short identifier.
    pub fn generate(&mut self) -> String {
        loop {
            let candidate = self
                .permutator
                .next()
                .expect("the identifier permutator always yields names");
            if !self.is_reserved(&candidate) {
                self.reserved.insert(candidate.clone());
                return candidate;
            }
        }
    }

    /// Returns a fresh identifier beginning with `prefix`.
    ///
    /// When the prefix itself is available it is returned unchanged; otherwise
    /// the first free `prefix{N}` is returned. The allocated name is always
    /// registered, so repeated calls never return the same identifier.
    ///
    /// # Errors
    ///
    /// Returns a [`NameGeneratorError`] when `prefix` cannot form a valid
    /// binding identifier (a leading digit, a space, a contextual keyword,
    /// ...). The generator never substitutes an unrelated name.
    pub fn generate_with_prefix(
        &mut self,
        prefix: impl Into<String>,
    ) -> Result<String, NameGeneratorError> {
        let prefix = prefix.into();

        if !is_valid_binding_identifier(&prefix) {
            return Err(NameGeneratorError { prefix });
        }

        if !self.is_reserved(&prefix) {
            self.reserved.insert(prefix.clone());
            return Ok(prefix);
        }

        let mut counter = 1_u32;
        loop {
            let candidate = format!("{prefix}{counter}");
            if !self.is_reserved(&candidate) {
                self.reserved.insert(candidate.clone());
                return Ok(candidate);
            }
            counter += 1;
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rules::test_support::analyze_with_tokens;

    #[test]
    fn avoids_model_symbols_and_reserves_only_referenced_host_globals() {
        let (_, model) =
            analyze_with_tokens("local a = 1\nlocal __R4_SELECT = 2\nreturn a + __R4_SELECT");

        let mut generator = NameGenerator::new(&model);
        assert!(generator.is_reserved(ENVIRONMENT_NAME));
        assert!(
            !generator.is_reserved("print"),
            "an unreferenced host global must not consume a short name"
        );
        assert!(
            !generator.is_reserved("game"),
            "an unreferenced Roblox global must not consume a short name"
        );

        let names: Vec<String> = (0..5).map(|_| generator.generate()).collect();
        let unique: std::collections::HashSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "generated names must be unique");

        for name in &names {
            assert!(
                !model.symbols.iter().any(|symbol| symbol.name == *name),
                "generated `{name}` collides with a model symbol"
            );
        }

        let prefixed = generator
            .generate_with_prefix("__R4_SELECT")
            .expect("the reserved prefix is a valid identifier");
        assert_ne!(
            prefixed, "__R4_SELECT",
            "the prefix collides with a model symbol"
        );
        assert_eq!(
            generator
                .generate_with_prefix("print")
                .expect("`print` is a valid prefix"),
            "print",
            "an unreferenced host global must remain available"
        );

        let (_, model) = analyze_with_tokens("print(1)\nreturn game");
        let generator = NameGenerator::new(&model);
        assert!(
            generator.is_reserved("print"),
            "a referenced global is reserved through the model"
        );
        assert!(
            generator.is_reserved("game"),
            "a referenced Roblox global is reserved through the model"
        );
    }

    #[test]
    fn an_invalid_prefix_is_a_typed_error() {
        let (_, model) = analyze_with_tokens("return 1");
        let mut generator = NameGenerator::new(&model);

        for prefix in ["1x", "", "not an identifier"] {
            let error = generator
                .generate_with_prefix(prefix)
                .expect_err("the prefix cannot begin an identifier");
            assert_eq!(error.code(), "name-generator/invalid-prefix");
            assert_eq!(error.prefix(), prefix);
        }
    }
}
