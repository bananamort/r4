//! Naming-style formatting for closed specifications and sanitized export keys.
//!
//! Closed specifications (`exact/`) bypass lexicon evidence checks while
//! pure module export keys pass [`sanitize::inspect`](super::sanitize::inspect).
//! Identifier legality checks always apply.

use crate::nodes::{is_valid_binding_identifier, is_valid_identifier};

use super::sanitize::{self, SanitizedName};

/// How a generated identifier is spelled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NamingStyle {
    /// PascalCase for services, camelCase for everything else.
    #[default]
    Conventional,
    /// Keep the source spelling when it is already a valid identifier.
    Preserve,
    /// Lower camel case.
    CamelCase,
    /// Upper camel case.
    PascalCase,
    /// Lowercase words joined by underscores.
    SnakeCase,
}

impl NamingStyle {
    /// Returns the stable spelling of this style.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Conventional => "conventional",
            Self::Preserve => "preserve",
            Self::CamelCase => "camelCase",
            Self::PascalCase => "PascalCase",
            Self::SnakeCase => "snake_case",
        }
    }
}

fn camel_case(tokens: &[String]) -> String {
    let mut name = String::new();
    for (index, token) in tokens.iter().enumerate() {
        if index == 0 {
            name.push_str(&token.to_ascii_lowercase());
        } else {
            push_capitalized(&mut name, token);
        }
    }
    name
}

fn pascal_case(tokens: &[String]) -> String {
    let mut name = String::new();
    for token in tokens {
        if is_uppercase_token(token) {
            name.push_str(token);
        } else {
            push_capitalized(&mut name, token);
        }
    }
    name
}

fn is_uppercase_token(token: &str) -> bool {
    token
        .chars()
        .any(|character| character.is_ascii_alphabetic())
        && token
            .chars()
            .all(|character| !character.is_ascii_lowercase())
}

fn push_capitalized(name: &mut String, token: &str) {
    let mut characters = token.chars();
    if let Some(first) = characters.next() {
        name.push(first.to_ascii_uppercase());
    }
    name.push_str(&characters.as_str().to_ascii_lowercase());
}

fn snake_case(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|token| token.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join("_")
}

fn preserve(candidate: &SanitizedName) -> String {
    if is_valid_identifier(&candidate.original) {
        return candidate.original.clone();
    }
    if candidate.separated {
        candidate.tokens.join("_")
    } else {
        candidate.tokens.concat()
    }
}

fn format_candidate(candidate: &SanitizedName, style: NamingStyle) -> Option<String> {
    let name = match style {
        NamingStyle::Conventional | NamingStyle::CamelCase => camel_case(&candidate.tokens),
        NamingStyle::Preserve => preserve(candidate),
        NamingStyle::PascalCase => pascal_case(&candidate.tokens),
        NamingStyle::SnakeCase => snake_case(&candidate.tokens),
    };
    is_valid_binding_identifier(&name).then_some(name)
}

/// Formats one sanitized export key with `style`.
pub(crate) fn format_text(input: &str, style: NamingStyle) -> Option<String> {
    format_candidate(&sanitize::inspect(input)?, style)
}

/// Formats a closed-specification name without lexicon evidence checks.
pub(crate) fn format_exact_text(input: &str, style: NamingStyle) -> Option<String> {
    format_candidate(&exact_sanitized(input)?, style)
}

fn exact_sanitized(input: &str) -> Option<SanitizedName> {
    let original = input.trim();
    if original.is_empty()
        || !original.is_ascii()
        || original.len() > 64
        || original.contains("__")
        || original.contains("--")
        || original.contains("  ")
    {
        return None;
    }
    let bytes = original.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        || !bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'_' | b'-'))
    {
        return None;
    }
    let tokens = sanitize::tokenize(original);
    if tokens.is_empty() {
        return None;
    }
    let separated = original
        .bytes()
        .any(|byte| matches!(byte, b' ' | b'_' | b'-'));
    Some(SanitizedName {
        original: original.to_owned(),
        tokens,
        separated,
    })
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn formats_styles_consistently() {
        assert_eq!(
            format_text("UIListLayout", NamingStyle::Conventional).as_deref(),
            Some("uiListLayout")
        );
        assert_eq!(
            format_text("UIListLayout", NamingStyle::PascalCase).as_deref(),
            Some("UIListLayout")
        );
        assert_eq!(
            format_exact_text("VRService", NamingStyle::PascalCase).as_deref(),
            Some("VRService")
        );
        assert_eq!(
            format_exact_text("IXPService", NamingStyle::PascalCase).as_deref(),
            Some("IXPService")
        );
        assert_eq!(
            format_exact_text("UIGradient", NamingStyle::Conventional).as_deref(),
            Some("uiGradient")
        );
        assert_eq!(
            format_exact_text("custom value", NamingStyle::Conventional).as_deref(),
            Some("customValue")
        );
        assert_eq!(
            format_exact_text("floor", NamingStyle::Conventional).as_deref(),
            Some("floor")
        );
        assert_eq!(
            format_exact_text("format", NamingStyle::Conventional).as_deref(),
            Some("format")
        );
        assert_eq!(format_exact_text("_bad", NamingStyle::Preserve), None);
        assert_eq!(format_exact_text("", NamingStyle::Preserve), None);
        assert_eq!(format_exact_text("a--b", NamingStyle::Preserve), None);
        assert_eq!(format_exact_text("-a", NamingStyle::Preserve), None);
        assert_eq!(format_exact_text("a.b", NamingStyle::Preserve), None);
        assert_eq!(format_exact_text("123", NamingStyle::Preserve), None);
        assert_eq!(
            format_exact_text(&"a".repeat(65), NamingStyle::Preserve),
            None
        );
        assert_eq!(
            format_text("ID", NamingStyle::PascalCase).as_deref(),
            Some("ID")
        );
        assert_eq!(
            format_text("UIListLayout", NamingStyle::SnakeCase).as_deref(),
            Some("ui_list_layout")
        );
        assert_eq!(
            format_text("math_helpers", NamingStyle::Preserve).as_deref(),
            Some("math_helpers")
        );
        assert_eq!(
            format_text("myModule_helper", NamingStyle::Preserve).as_deref(),
            Some("myModule_helper")
        );
        assert_eq!(
            format_text("Inventory_v2", NamingStyle::Preserve).as_deref(),
            Some("Inventory_v2")
        );
        assert_eq!(
            format_text("math_helpers", NamingStyle::PascalCase).as_deref(),
            Some("MathHelpers")
        );
        assert_eq!(
            format_text("A-Chassis Tune", NamingStyle::Preserve),
            None,
            "an arbitrary single-letter prefix must fail closed"
        );
        assert_eq!(
            format_text("Chassis Tune", NamingStyle::Preserve).as_deref(),
            Some("Chassis_Tune")
        );
        for keyword in ["read", "write", "typeof"] {
            assert_eq!(
                format_text(keyword, NamingStyle::Preserve),
                None,
                "`{keyword}` cannot name a binding"
            );
        }
    }
}
