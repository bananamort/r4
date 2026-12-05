//! Naming-style formatting for open strings and closed exact specifications.
//!
//! The heuristic matchers extract raw `&str` values and delegate open-string
//! safety checks to the pure [`sanitize`](super::super::sanitize) pipeline.
//! Closed service/class/property spellings bypass the lexicon but still pass
//! identifier, placeholder and conflict checks. This module owns the formatting
//! half: it records the candidate's original spelling, its tokenization and
//! separator style, then applies `NamingStyle`, compound joining and
//! binding-identifier validity.

use crate::nodes::{is_valid_binding_identifier, is_valid_identifier};

use super::super::sanitize::{self, SanitizedName};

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

/// Formats one open user string with `style`.
///
/// Open strings must earn acceptance from the pure sanitizer and lexicon.
pub(crate) fn format_text(input: &str, style: NamingStyle) -> Option<String> {
    format_candidate(&sanitize::inspect(input)?, style)
}

/// Formats a closed-specification name without lexicon evidence checks.
///
/// Exact names come from audited catalogs (services, classes, stdlib members,
/// callback roles and caller-defined rules), so the spelling is already known.
/// Only identifier legality and `NamingStyle` formatting are applied here.
pub(crate) fn format_exact_text(input: &str, style: NamingStyle) -> Option<String> {
    format_candidate(&exact_sanitized(input)?, style)
}

/// Validates an exact spelling without lexicon evidence checks.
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

/// Formats a receiver and property as one identifier.
///
/// Overlapping case-insensitive boundary tokens collapse so `selectable` +
/// `SelectableButton` becomes `selectableButton`, not
/// `selectableSelectableButton`. When the property is entirely consumed by the
/// overlap, the read adds no new suffix and is rejected instead of duplicating
/// the receiver. A separated receiver uses `_` before the suffix, but the
/// suffix keeps the property's own style: camelCase stays camelCase and a
/// separated property keeps underscores. Space/hyphen receivers are normalized
/// to underscores in their stem.
pub(crate) fn format_compound(
    receiver: &str,
    property: &str,
    style: NamingStyle,
) -> Option<String> {
    let receiver = sanitize::inspect(receiver)?;
    let property = sanitize::inspect(property)?;
    format_compound_parts(receiver, property, style)
}

/// Formats a compound whose receiver came from a closed exact catalog.
///
/// The receiver spelling is already audited, so neither half needs the
/// open-string lexicon. Identifier legality and placeholder/conflict checks
/// still apply.
pub(crate) fn format_compound_exact(
    receiver: &str,
    property: &str,
    style: NamingStyle,
) -> Option<String> {
    if !clean_receiver_exact(receiver) {
        return None;
    }
    format_compound_parts(
        exact_sanitized(receiver)?,
        exact_sanitized(property)?,
        style,
    )
}

/// Formats an audited engine property on an open-string receiver.
///
/// The receiver still has to earn sanitizer acceptance; only the property
/// spelling is fixed by the closed engine-property catalog.
pub(crate) fn format_compound_exact_property(
    receiver: &str,
    property: &str,
    style: NamingStyle,
) -> Option<String> {
    if !clean_receiver(receiver) {
        return None;
    }
    format_compound_parts(
        sanitize::inspect(receiver)?,
        exact_sanitized(property)?,
        style,
    )
}

fn format_compound_parts(
    receiver: SanitizedName,
    property: SanitizedName,
    style: NamingStyle,
) -> Option<String> {
    let overlap = boundary_overlap(&receiver.tokens, &property.tokens);
    if overlap == property.tokens.len() {
        return None;
    }
    let separated = receiver.separated || property.separated;
    let boundary_tokens = &property.tokens[overlap..];
    let receiver_stem = if is_valid_identifier(&receiver.original) {
        receiver.original.clone()
    } else {
        receiver.tokens.join("_")
    };
    let boundary_suffix = if property.separated {
        boundary_tokens.join("_")
    } else {
        boundary_tokens.concat()
    };
    let separator = if separated { "_" } else { "" };
    let original = format!("{receiver_stem}{separator}{boundary_suffix}");
    let mut tokens = receiver.tokens;
    tokens.extend(property.tokens.into_iter().skip(overlap));
    let candidate = SanitizedName {
        tokens,
        original,
        separated,
    };
    format_candidate(&candidate, style)
}

/// Returns the longest case-insensitive suffix/prefix token overlap.
fn boundary_overlap(receiver: &[String], property: &[String]) -> usize {
    let limit = receiver.len().min(property.len());
    for length in (1..=limit).rev() {
        let receiver_suffix = &receiver[receiver.len() - length..];
        let property_prefix = &property[..length];
        if receiver_suffix
            .iter()
            .zip(property_prefix)
            .all(|(left, right)| left.eq_ignore_ascii_case(right))
        {
            return length;
        }
    }
    0
}

const PLACEHOLDER_RECEIVERS: &[&str] = &["obj", "inst", "data", "value", "self"];

/// Returns whether a tracked receiver name is clean enough to seed a compound.
///
/// Placeholder names, one-letter names, numbered/dirty names, leading
/// underscores and existing conflict suffixes are rejected. A receiver that
/// was itself named by an earlier heuristic line uses its semantic stem, so
/// `v3.Health` is judged by the stem (`boss`, `humanoid`, ...), not by `v3`.
pub(crate) fn clean_receiver(input: &str) -> bool {
    clean_receiver_exact(input) && sanitize::inspect(input).is_some()
}

/// Like [`clean_receiver`], but for receivers whose spelling is exact.
///
/// The lexical evidence gate is skipped; identifier legality, placeholder and
/// conflict-suffix checks still apply.
pub(crate) fn clean_receiver_exact(input: &str) -> bool {
    is_valid_identifier(input)
        && !input.starts_with('_')
        && !PLACEHOLDER_RECEIVERS.contains(&input)
        && !has_conflict_suffix(input)
}

fn has_conflict_suffix(input: &str) -> bool {
    input.rsplit_once('_').is_some_and(|(_, suffix)| {
        !suffix.is_empty() && suffix.chars().all(|character| character.is_ascii_digit())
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
        assert_eq!(
            format_compound_exact_property("camera", "CFrame", NamingStyle::Conventional)
                .as_deref(),
            Some("cameraCFrame")
        );
        for keyword in ["read", "write", "typeof"] {
            assert_eq!(
                format_text(keyword, NamingStyle::Preserve),
                None,
                "`{keyword}` cannot name a binding"
            );
        }
    }

    #[test]
    fn compound_boundaries_collapse_without_dropping_the_receiver() {
        assert_eq!(
            format_compound("selectable", "SelectableButton", NamingStyle::Conventional).as_deref(),
            Some("selectableButton")
        );
        assert_eq!(
            format_compound("localPlayer", "PlayerScripts", NamingStyle::Conventional).as_deref(),
            Some("localPlayerScripts")
        );
        assert_eq!(
            format_compound(
                "localPlayerGui",
                "PlayerGuiScreen",
                NamingStyle::Conventional
            )
            .as_deref(),
            Some("localPlayerGuiScreen")
        );
        assert_eq!(
            format_compound("mazeGeneratorPlugin", "Plugin", NamingStyle::Conventional),
            None,
            "a property fully consumed by the overlap adds no new suffix"
        );
        assert_eq!(
            format_compound("selectable", "SelectableButton", NamingStyle::Preserve).as_deref(),
            Some("selectableButton")
        );
        assert_eq!(
            format_compound("my_player", "PlayerScripts", NamingStyle::Preserve).as_deref(),
            Some("my_player_Scripts")
        );
        assert_eq!(
            format_compound("my_player", "PlayerScripts", NamingStyle::Conventional).as_deref(),
            Some("myPlayerScripts")
        );
        assert_eq!(
            format_compound("my_player", "WalkSpeed", NamingStyle::Preserve).as_deref(),
            Some("my_player_WalkSpeed")
        );
        assert_eq!(
            format_compound("my_player", "WalkSpeed", NamingStyle::Conventional).as_deref(),
            Some("myPlayerWalkSpeed")
        );
        assert_eq!(
            format_compound("A-B", "WalkSpeed", NamingStyle::Preserve),
            None,
            "an unanchored single-letter receiver fails closed"
        );
        assert_eq!(
            format_compound("A-B", "B-C", NamingStyle::Preserve),
            None,
            "single-letter-only compounds fail closed"
        );
        assert_eq!(
            format_compound("A B", "B C", NamingStyle::Preserve),
            None,
            "single-letter-only compounds fail closed"
        );
        assert_eq!(
            format_compound_exact_property("camera", "CFrame", NamingStyle::Conventional)
                .as_deref(),
            Some("cameraCFrame")
        );
    }

    #[test]
    fn exact_receivers_and_engine_properties_bypass_the_open_lexicon() {
        assert_eq!(
            format_compound_exact("IXPService", "XtpConfig", NamingStyle::Conventional).as_deref(),
            Some("ixpServiceXtpConfig")
        );
        assert_eq!(
            format_compound_exact("BillboardGui", "Adornee", NamingStyle::Conventional).as_deref(),
            Some("billboardGuiAdornee")
        );
        assert_eq!(
            format_compound_exact_property("camera", "CFrame", NamingStyle::Conventional)
                .as_deref(),
            Some("cameraCFrame")
        );
        assert_eq!(
            format_compound_exact_property(
                "basePart",
                "AssemblyLinearVelocity",
                NamingStyle::Conventional
            )
            .as_deref(),
            Some("basePartAssemblyLinearVelocity")
        );
        assert_eq!(
            format_compound_exact("obj", "Anything", NamingStyle::Conventional),
            None,
            "placeholder receivers still fail closed"
        );
        assert_eq!(
            format_compound_exact("boss_2", "Anything", NamingStyle::Conventional),
            None,
            "conflict suffixes still fail closed"
        );
        assert_eq!(
            format_compound_exact("_hidden", "Anything", NamingStyle::Conventional),
            None,
            "leading underscores still fail closed"
        );
        assert!(
            clean_receiver_exact("IXPService"),
            "the exact spelling bypasses the open lexicon"
        );
        assert!(!clean_receiver("IXPService"));
    }

    #[test]
    fn conflict_suffix_and_edges_are_cleanly_distinguished() {
        assert!(clean_receiver("humanoid"));
        assert!(clean_receiver("camera"));
        assert!(clean_receiver("Players"));

        for rejected in [
            "obj",
            "inst",
            "data",
            "value",
            "self",
            "a",
            "v2",
            "v12",
            "L_16_forvar2",
            "boss_2",
            "_hidden",
            "not an identifier",
        ] {
            assert!(!clean_receiver(rejected), "`{rejected}` must be rejected");
        }
    }
}
