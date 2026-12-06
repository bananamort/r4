//! Naming-style formatting for open strings and closed exact specifications.
//!
//! Closed specifications (`exact/`) bypass open-string lexicon evidence on the
//! proven segment only: an `Exact` receiver exempts only the receiver while an
//! open property still passes [`sanitize::inspect`](super::sanitize::inspect).
//! Identifier legality and placeholder checks always apply.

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

/// Formats one open user string with `style`.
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

/// Formats a compound `(receiver, property)` candidate, exempting ONLY halves
/// marked exact by their closed provenance.
pub(crate) fn format_property_compound(
    receiver: &str,
    receiver_exact: bool,
    property: &str,
    property_exact: bool,
    style: NamingStyle,
) -> Option<String> {
    let receiver_ok = if receiver_exact {
        clean_receiver_exact(receiver)
    } else {
        clean_receiver(receiver)
    };
    if !receiver_ok {
        return None;
    }
    let receiver_parts = if receiver_exact {
        exact_sanitized(receiver)?
    } else {
        sanitize::inspect(receiver)?
    };
    let property_parts = if property_exact {
        exact_sanitized(property)?
    } else {
        sanitize::inspect(property)?
    };
    format_compound_parts(receiver_parts, property_parts, property_exact, style)
}

fn format_compound_parts(
    receiver: SanitizedName,
    property: SanitizedName,
    property_exact: bool,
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
    let token_original = format!("{receiver_stem}{separator}{boundary_suffix}");
    let original = if style == NamingStyle::Preserve && property_exact {
        preserved_property_suffix(&property, overlap)
            .map(|suffix| format!("{receiver_stem}{separator}{suffix}"))
            .filter(|original| is_valid_identifier(original))
            .unwrap_or(token_original)
    } else {
        token_original
    };
    let mut tokens = receiver.tokens;
    tokens.extend(property.tokens.into_iter().skip(overlap));
    let candidate = SanitizedName {
        tokens,
        original,
        separated,
    };
    format_candidate(&candidate, style)
}

/// Returns the exact property spelling after the tokens already supplied by the
/// receiver, so an underscored API property keeps its audited punctuation under
/// [`NamingStyle::Preserve`] instead of being split at the underscore.
fn preserved_property_suffix(property: &SanitizedName, overlap: usize) -> Option<String> {
    if overlap == 0 {
        return Some(property.original.clone());
    }
    let mut offset = 0_usize;
    for (index, token) in property.tokens.iter().enumerate() {
        let position = property.original.get(offset..)?.find(token.as_str())? + offset;
        offset = position + token.len();
        if index + 1 == overlap {
            let suffix = property
                .original
                .get(offset..)?
                .trim_start_matches([' ', '_', '-']);
            return (!suffix.is_empty()).then(|| suffix.to_owned());
        }
    }
    None
}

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

/// Returns whether an open receiver name is clean enough to seed a compound.
pub(crate) fn clean_receiver(input: &str) -> bool {
    clean_receiver_exact(input) && sanitize::inspect(input).is_some()
}

/// Like [`clean_receiver`], for receivers from a closed exact specification.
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
            format_property_compound("camera", false, "CFrame", true, NamingStyle::Conventional)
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
    fn exact_underscored_properties_keep_their_audited_spelling() {
        assert_eq!(
            format_property_compound(
                "lighting",
                false,
                "ColorShift_Bottom",
                true,
                NamingStyle::Preserve
            )
            .as_deref(),
            Some("lighting_ColorShift_Bottom")
        );
        assert_eq!(
            format_property_compound(
                "Lighting",
                true,
                "ColorShift_Top",
                true,
                NamingStyle::Preserve
            )
            .as_deref(),
            Some("Lighting_ColorShift_Top")
        );
        assert_eq!(
            format_property_compound(
                "ColorShift",
                false,
                "ColorShift_Bottom",
                true,
                NamingStyle::Preserve
            )
            .as_deref(),
            Some("ColorShift_Bottom"),
            "the overlapping exact prefix must not be duplicated"
        );
        assert_eq!(
            format_property_compound(
                "lighting",
                false,
                "ColorShift_Bottom",
                true,
                NamingStyle::CamelCase
            )
            .as_deref(),
            Some("lightingColorShiftBottom"),
            "non-preserve styles still normalize the audited spelling"
        );
        assert_eq!(
            format_property_compound("lighting", false, "my_player", false, NamingStyle::Preserve)
                .as_deref(),
            Some("lighting_my_player"),
            "open underscored properties keep the existing formatting"
        );
    }

    #[test]
    fn compound_boundaries_collapse_without_dropping_the_receiver() {
        assert_eq!(
            format_property_compound(
                "selectable",
                false,
                "SelectableButton",
                false,
                NamingStyle::Conventional
            )
            .as_deref(),
            Some("selectableButton")
        );
        assert_eq!(
            format_property_compound(
                "localPlayer",
                false,
                "PlayerScripts",
                false,
                NamingStyle::Conventional
            )
            .as_deref(),
            Some("localPlayerScripts")
        );
        assert_eq!(
            format_property_compound(
                "localPlayerGui",
                false,
                "PlayerGuiScreen",
                false,
                NamingStyle::Conventional
            )
            .as_deref(),
            Some("localPlayerGuiScreen")
        );
        assert_eq!(
            format_property_compound(
                "mazeGeneratorPlugin",
                false,
                "Plugin",
                false,
                NamingStyle::Conventional
            ),
            None,
            "a property fully consumed by the overlap adds no new suffix"
        );
        assert_eq!(
            format_property_compound(
                "selectable",
                false,
                "SelectableButton",
                false,
                NamingStyle::Preserve
            )
            .as_deref(),
            Some("selectableButton")
        );
        assert_eq!(
            format_property_compound(
                "my_player",
                false,
                "PlayerScripts",
                false,
                NamingStyle::Preserve
            )
            .as_deref(),
            Some("my_player_Scripts")
        );
        assert_eq!(
            format_property_compound(
                "my_player",
                false,
                "PlayerScripts",
                false,
                NamingStyle::Conventional
            )
            .as_deref(),
            Some("myPlayerScripts")
        );
        assert_eq!(
            format_property_compound("my_player", false, "WalkSpeed", true, NamingStyle::Preserve)
                .as_deref(),
            Some("my_player_WalkSpeed")
        );
        assert_eq!(
            format_property_compound(
                "my_player",
                false,
                "WalkSpeed",
                true,
                NamingStyle::Conventional
            )
            .as_deref(),
            Some("myPlayerWalkSpeed")
        );
        assert_eq!(
            format_property_compound("A-B", false, "WalkSpeed", true, NamingStyle::Preserve),
            None,
            "an unanchored single-letter receiver fails closed"
        );
        assert_eq!(
            format_property_compound("A-B", false, "B-C", false, NamingStyle::Preserve),
            None,
            "single-letter-only compounds fail closed"
        );
    }

    #[test]
    fn exact_receivers_exempt_only_the_receiver_not_open_properties() {
        assert_eq!(
            format_property_compound(
                "IXPService",
                true,
                "XtpConfig",
                false,
                NamingStyle::Conventional
            ),
            None,
            "open property `XtpConfig` must fail sanitize even on an exact receiver"
        );
        assert_eq!(
            format_property_compound(
                "BillboardGui",
                true,
                "Adornee",
                true,
                NamingStyle::Conventional
            )
            .as_deref(),
            Some("billboardGuiAdornee")
        );
        assert_eq!(
            format_property_compound(
                "HapticService",
                true,
                "VibrationEnabled",
                false,
                NamingStyle::Conventional
            )
            .as_deref(),
            Some("hapticServiceVibrationEnabled")
        );
        assert_eq!(
            format_property_compound("camera", false, "CFrame", true, NamingStyle::Conventional)
                .as_deref(),
            Some("cameraCFrame")
        );
        assert_eq!(
            format_property_compound(
                "basePart",
                false,
                "AssemblyLinearVelocity",
                true,
                NamingStyle::Conventional
            )
            .as_deref(),
            Some("basePartAssemblyLinearVelocity")
        );
        assert_eq!(
            format_property_compound("obj", true, "Adornee", true, NamingStyle::Conventional),
            None,
            "placeholder receivers still fail closed"
        );
        assert_eq!(
            format_property_compound("boss_2", true, "Adornee", true, NamingStyle::Conventional),
            None,
            "conflict suffixes still fail closed"
        );
        assert_eq!(
            format_property_compound("_hidden", true, "Adornee", true, NamingStyle::Conventional),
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
