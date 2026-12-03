//! Lua lexical rules that syntax nodes need without depending on the
//! processing layer or the semantic model.

const KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

/// Luau contextual keywords that cannot name a binding.
///
/// They are lexically valid identifiers and remain valid table keys, but a
/// binding with one of these names can become a keyword in a type position
/// (`read.Foo`, `write.Foo`, `typeof.Foo`). Other Luau contextual words such as
/// `type`, `export`, `declare` and `continue` remain valid binding names: they
/// are only special in bare statement forms that a variable reference cannot
/// occupy, and round-trip safely in qualified type fields.
pub(crate) const BINDING_KEYWORDS: &[&str] = &["read", "write", "typeof"];

/// Returns whether `identifier` can be written as a Lua name.
///
/// This accepts ASCII identifiers that do not begin with a digit and rejects
/// every reserved word. Fields written with bracket syntax can still use other
/// strings; this predicate only answers whether dot/field syntax is valid.
pub(crate) fn is_valid_identifier(identifier: &str) -> bool {
    !identifier.is_empty()
        && identifier.is_ascii()
        && identifier
            .char_indices()
            .all(|(i, c)| c.is_alphabetic() || c == '_' || (c.is_ascii_digit() && i > 0))
        && !KEYWORDS.contains(&identifier)
}

/// Returns whether `identifier` can be used for a newly introduced binding.
///
/// In addition to the lexical rules, this rejects the contextual keywords in
/// [`BINDING_KEYWORDS`]. [`is_valid_identifier`] deliberately stays permissive
/// for table fields and conversion, where those spellings never create a
/// binding.
pub(crate) fn is_valid_binding_identifier(identifier: &str) -> bool {
    is_valid_identifier(identifier) && !BINDING_KEYWORDS.contains(&identifier)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn is_valid_identifier_is_true() {
        assert!(is_valid_identifier("hello"));
        assert!(is_valid_identifier("foo"));
        assert!(is_valid_identifier("bar"));
        assert!(is_valid_identifier("VAR"));
        assert!(is_valid_identifier("_VAR"));
        assert!(is_valid_identifier("_0"));
        assert!(is_valid_identifier("read"));
        assert!(is_valid_identifier("write"));
        assert!(is_valid_identifier("typeof"));
    }

    #[test]
    fn is_valid_binding_identifier_rejects_contextual_keywords() {
        assert!(is_valid_binding_identifier("reader"));
        assert!(is_valid_binding_identifier("writable"));
        assert!(is_valid_binding_identifier("typeofValue"));
        assert!(is_valid_binding_identifier("type"));
        assert!(is_valid_binding_identifier("export"));
        assert!(is_valid_binding_identifier("declare"));
        assert!(is_valid_binding_identifier("continue"));
        assert!(!is_valid_binding_identifier("read"));
        assert!(!is_valid_binding_identifier("write"));
        assert!(!is_valid_binding_identifier("typeof"));
        assert!(!is_valid_binding_identifier("local"));
        assert!(!is_valid_binding_identifier("goto"));
    }

    #[test]
    fn is_valid_identifier_is_false() {
        assert!(!is_valid_identifier(""));
        assert!(!is_valid_identifier("$hello"));
        assert!(!is_valid_identifier(" "));
        assert!(!is_valid_identifier("5"));
        assert!(!is_valid_identifier("1bar"));
        assert!(!is_valid_identifier("var "));
        assert!(!is_valid_identifier("sp ace"));
        // `goto` is reserved from Lua 5.2 on, so a field expression would not
        // parse in every supported dialect.
        assert!(!is_valid_identifier("goto"));
    }
}
