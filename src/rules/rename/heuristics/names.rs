//! Basic candidate safety, word tokenization and naming-style formatting.
//!
//! This is the deliberately small Step 2 gate. It only rejects structurally
//! unusable strings; the full quality scorer is a later step. Every accepted
//! candidate is tokenized here so all matchers format names consistently.

use crate::nodes::{is_valid_binding_identifier, is_valid_identifier};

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

/// A candidate string that passed the structural gate, split into words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CandidateName {
    tokens: Vec<String>,
    original: String,
    separated: bool,
}

/// Validates `input` and tokenizes it, or fails closed.
///
/// The checks reject empty or punctuation-only input, fewer than two ASCII
/// letters, leading digits or underscores, repeated separators, non-alphanumeric
/// edges, long digit runs, digit-heavy strings and opaque lowercase hashes.
/// Clean identifiers such as `"MaxHealth"`, `"AK-47"`, `"Left Arm"` and
/// `"math_helpers"` pass.
pub(crate) fn inspect(input: &str) -> Option<CandidateName> {
    let original = input.trim();
    if original.is_empty() {
        return None;
    }

    let first = original.chars().next()?;
    let last = original.chars().next_back()?;
    if !first.is_ascii_alphanumeric() || !last.is_ascii_alphanumeric() || first.is_ascii_digit() {
        return None;
    }
    if original.contains("__") || original.contains("--") || original.contains("  ") {
        return None;
    }

    let mut letters = 0_usize;
    let mut digits = 0_usize;
    let mut max_digit_run = 0_usize;
    let mut digit_run = 0_usize;
    let mut previous_separator = false;
    for character in original.chars() {
        if character.is_ascii_alphabetic() {
            letters += 1;
            digit_run = 0;
        } else if character.is_ascii_digit() {
            digits += 1;
            digit_run += 1;
            max_digit_run = max_digit_run.max(digit_run);
        } else {
            digit_run = 0;
        }

        let separator = character == ' ' || character == '_' || character == '-';
        if separator {
            if previous_separator {
                return None;
            }
            previous_separator = true;
        } else if character.is_ascii_alphanumeric() {
            previous_separator = false;
        } else {
            return None;
        }
    }

    if letters < 2 || max_digit_run >= 3 || digits > letters {
        return None;
    }

    let tokens = tokenize(original);
    if tokens.is_empty() {
        return None;
    }

    for token in &tokens[..tokens.len().saturating_sub(1)] {
        if token.chars().all(|character| character.is_ascii_digit()) {
            return None;
        }
    }
    for token in &tokens {
        if is_opaque_hex_hash(token) {
            return None;
        }
    }

    Some(CandidateName {
        tokens,
        original: original.to_owned(),
        separated: original
            .chars()
            .any(|character| character == ' ' || character == '_' || character == '-'),
    })
}

fn is_opaque_hex_hash(token: &str) -> bool {
    token.len() >= 6
        && token.chars().any(|character| character.is_ascii_digit())
        && token
            .chars()
            .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character))
}

fn tokenize(input: &str) -> Vec<String> {
    let characters: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut current = String::new();

    for (index, character) in characters.iter().copied().enumerate() {
        if !character.is_ascii_alphanumeric() {
            push_token(&mut tokens, &mut current);
            continue;
        }

        let previous = index.checked_sub(1).map(|index| characters[index]);
        let next = characters.get(index + 1).copied();
        let boundary = match previous {
            None => false,
            Some(previous) if character.is_ascii_digit() => previous.is_ascii_alphabetic(),
            Some(previous) if character.is_ascii_uppercase() => {
                previous.is_ascii_lowercase()
                    || previous.is_ascii_digit()
                    || (previous.is_ascii_uppercase()
                        && next.is_some_and(|next| next.is_ascii_lowercase()))
            }
            Some(previous) => previous.is_ascii_digit(),
        };
        if boundary {
            push_token(&mut tokens, &mut current);
        }
        current.push(character);
    }

    push_token(&mut tokens, &mut current);
    tokens
}

fn push_token(tokens: &mut Vec<String>, current: &mut String) {
    if !current.is_empty() {
        tokens.push(std::mem::take(current));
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

fn preserve(candidate: &CandidateName) -> String {
    if is_valid_identifier(&candidate.original) {
        return candidate.original.clone();
    }
    if candidate.separated {
        candidate.tokens.join("_")
    } else {
        candidate.tokens.concat()
    }
}

fn format_candidate(candidate: &CandidateName, style: NamingStyle) -> Option<String> {
    let name = match style {
        NamingStyle::Conventional | NamingStyle::CamelCase => camel_case(&candidate.tokens),
        NamingStyle::Preserve => preserve(candidate),
        NamingStyle::PascalCase => pascal_case(&candidate.tokens),
        NamingStyle::SnakeCase => snake_case(&candidate.tokens),
    };
    is_valid_binding_identifier(&name).then_some(name)
}

/// Formats one source string with `style`.
pub(crate) fn format_text(input: &str, style: NamingStyle) -> Option<String> {
    format_candidate(&inspect(input)?, style)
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
    let receiver = inspect(receiver)?;
    let property = inspect(property)?;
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
    let candidate = CandidateName {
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
    is_valid_identifier(input)
        && inspect(input).is_some()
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
    fn tokenizes_case_and_separators() {
        assert_eq!(
            tokenize("UIListLayout"),
            vec!["UI".to_owned(), "List".to_owned(), "Layout".to_owned()]
        );
        assert_eq!(tokenize("CFrame"), vec!["C".to_owned(), "Frame".to_owned()]);
        assert_eq!(
            tokenize("humanoid.WalkSpeed"),
            vec!["humanoid".to_owned(), "Walk".to_owned(), "Speed".to_owned()]
        );
        assert_eq!(
            tokenize("A-Chassis Tune"),
            vec!["A".to_owned(), "Chassis".to_owned(), "Tune".to_owned()]
        );
    }

    #[test]
    fn rejects_garbage_but_keeps_clean_names() {
        for rejected in [
            "",
            "!!!",
            "1",
            "A",
            "v2",
            "q1",
            "123Part",
            "_KNoClip",
            "__sb_source",
            "ReactFiber.new",
            "fromClient-",
            "a--b",
            "SCP-079_1",
            "L_16_forvar2",
            "acb227",
        ] {
            assert!(inspect(rejected).is_none(), "`{rejected}` must be rejected");
        }

        for accepted in [
            "Left Arm",
            "AK-47",
            "A-Chassis Tune",
            "ID",
            "MaxHealth",
            "math_helpers",
            "UIListLayout",
            "CFrame",
            "btn",
            "plr",
            "cfg",
            "txt",
        ] {
            assert!(inspect(accepted).is_some(), "`{accepted}` must pass");
        }
    }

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
            format_text("VRService", NamingStyle::PascalCase).as_deref(),
            Some("VRService")
        );
        assert_eq!(
            format_text("IXPService", NamingStyle::PascalCase).as_deref(),
            Some("IXPService")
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
            format_compound("camera", "CFrame", NamingStyle::Conventional).as_deref(),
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
            format_compound("A-B", "WalkSpeed", NamingStyle::Preserve).as_deref(),
            Some("A_B_WalkSpeed")
        );
        assert_eq!(
            format_compound("A-B", "B-C", NamingStyle::Preserve).as_deref(),
            Some("A_B_C")
        );
        assert_eq!(
            format_compound("A B", "B C", NamingStyle::Preserve).as_deref(),
            Some("A_B_C")
        );
        assert_eq!(
            format_compound("camera", "CFrame", NamingStyle::Conventional).as_deref(),
            Some("cameraCFrame")
        );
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
