//! Pure candidate-string sanitization and tokenization.
//!
//! This module takes `&str` and returns a [`SanitizedName`]; it never inspects
//! an AST, a semantic model, a module resolver, or a dialect. Doubt fails
//! closed: an unknown piece, an unanchored digit or single-letter token, an
//! implausible short mash, or a low-confidence segmentation returns `None`.

mod lexicon;
mod lexicon_data;

/// Longest accepted candidate before tokenization.
const MAX_LENGTH: usize = 64;
/// A candidate must contain at least two ASCII letters.
const MIN_LETTERS: usize = 2;
/// More than two consecutive digits is an obfuscated-number marker.
const MAX_DIGIT_RUN: usize = 2;
/// Minimum length for keyboard-row detection. Six avoids `powertype`.
const ROW_MIN: usize = 6;
/// Minimum length for alphabet-sequence detection.
const ALPHABET_MIN: usize = 5;

const KEYBOARD_ROWS: [&str; 6] = [
    "qwertyuiop",
    "asdfghjkl",
    "zxcvbnm",
    "poiuytrewq",
    "lkjhgfdsa",
    "mnbvcxz",
];
const ALPHABET_FORWARD: &str = "abcdefghijklmnopqrstuvwxyz";
const ALPHABET_REVERSE: &str = "zyxwvutsrqponmlkjihgfedcba";

/// A string that passed sanitization, split into words for formatting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SanitizedName {
    pub(crate) original: String,
    pub(crate) tokens: Vec<String>,
    pub(crate) separated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenClass {
    Strong,
    Acronym,
    Short,
    Single,
    Digits,
}

/// Validates `input` and tokenizes it, or fails closed.
pub(crate) fn inspect(input: &str) -> Option<SanitizedName> {
    let trimmed = input.trim();
    if trimmed.is_empty()
        || !trimmed.is_ascii()
        || trimmed.len() > MAX_LENGTH
        || trimmed.contains('<')
        || trimmed.contains('>')
    {
        return None;
    }

    let (original, separated, stripped_leading_separator) = clean_outer(trimmed)?;
    if original.len() > MAX_LENGTH {
        return None;
    }

    let bytes = original.as_bytes();
    let mut letters = 0_usize;
    let mut digits = 0_usize;
    let mut max_digit_run = 0_usize;
    let mut digit_run = 0_usize;
    for &byte in bytes {
        if byte.is_ascii_alphabetic() {
            letters += 1;
            digit_run = 0;
        } else if byte.is_ascii_digit() {
            digits += 1;
            digit_run += 1;
            max_digit_run = max_digit_run.max(digit_run);
        } else if is_separator_byte(byte) {
            digit_run = 0;
        } else {
            return None;
        }
    }

    if letters < MIN_LETTERS || max_digit_run > MAX_DIGIT_RUN || digits > letters {
        return None;
    }
    if is_engine_internal(&original) || has_decompiler_marker(&original) {
        return None;
    }

    let lower = original.to_ascii_lowercase();
    if is_hex_hash(&original)
        || has_alternating_hash(&original)
        || has_confusable_barcode(&lower)
        || has_repeated_shape(&lower)
        || has_keyboard_row(&lower)
        || has_alphabet_run(&lower)
    {
        return None;
    }

    let mut raw_tokens = Vec::new();
    for segment in original.split(is_separator) {
        if segment.is_empty() {
            continue;
        }
        raw_tokens.extend(tokenize(segment));
    }
    let multi_part = raw_tokens.len() >= 2;
    let mut tokens = Vec::new();
    let mut unknown_proper_index: Option<usize> = None;
    for raw in raw_tokens {
        if is_ascii_digits(&raw) {
            tokens.push(raw);
            continue;
        }
        if is_hex_word(&raw.to_ascii_lowercase()) {
            return None;
        }
        if let Some(decoded) = lexicon::decode(&raw) {
            tokens.extend(decoded);
        } else if multi_part
            && unknown_proper_index.is_none()
            && is_delimited_proper_piece(&raw, separated)
        {
            unknown_proper_index = Some(tokens.len());
            tokens.push(raw);
        } else {
            return None;
        }
    }
    if tokens.is_empty() {
        return None;
    }

    let mut strong = 0_usize;
    let mut strong_four_plus = 0_usize;
    let mut acronyms = 0_usize;
    let mut shorts = 0_usize;
    let mut singles = 0_usize;
    let mut alphabetic = 0_usize;
    let mut digit_tokens = 0_usize;
    for (index, token) in tokens.iter().enumerate() {
        if is_ascii_digits(token) {
            digit_tokens += 1;
            if token.len() > MAX_DIGIT_RUN {
                return None;
            }
            if index == 0 {
                return None;
            }
            if index + 1 == tokens.len() {
                continue;
            }
            let previous = tokens.get(index - 1)?;
            let next = tokens.get(index + 1)?;
            if !is_alpha_token(previous) || !is_alpha_token(next) {
                return None;
            }
            if is_rig_digit(&tokens, index) || is_dimension_digit(&tokens, index) {
                continue;
            }
            let previous_class = classify_piece(previous)?;
            let next_class = classify_piece(next)?;
            if previous_class != TokenClass::Strong && next_class != TokenClass::Strong {
                return None;
            }
            continue;
        }

        let token_lower = token.to_ascii_lowercase();
        if has_repeated_shape(&token_lower)
            || has_keyboard_row(&token_lower)
            || has_alphabet_run(&token_lower)
            || has_confusable_barcode(&token_lower)
            || is_hex_word(&token_lower)
        {
            return None;
        }
        if unknown_proper_index == Some(index) {
            alphabetic += 1;
            continue;
        }
        match classify_piece(token)? {
            TokenClass::Strong => {
                strong += 1;
                if token.len() >= 4 {
                    strong_four_plus += 1;
                }
            }
            TokenClass::Acronym => acronyms += 1,
            TokenClass::Short => shorts += 1,
            TokenClass::Single => singles += 1,
            TokenClass::Digits => return None,
        }
        alphabetic += 1;
    }

    if digit_tokens > 2 || alphabetic == 0 {
        return None;
    }
    if shorts > 2 || singles > 1 {
        return None;
    }
    if unknown_proper_index.is_some() && (strong_four_plus == 0 || singles > 0) {
        return None;
    }

    let mut domain_alphanumeric_single = false;
    if singles == 1 {
        let index = tokens
            .iter()
            .position(|token| classify_piece(token) == Some(TokenClass::Single))?;
        let single_lower = tokens[index].to_ascii_lowercase();
        let axis = matches!(single_lower.as_str(), "x" | "y" | "z");
        let version = single_lower == "v"
            && tokens
                .get(index + 1)
                .is_some_and(|token| is_ascii_digits(token));
        let rig = single_lower == "r"
            && tokens
                .get(index + 1)
                .is_some_and(|token| matches!(token.as_str(), "6" | "15"));
        let dimension = single_lower == "d"
            && index
                .checked_sub(1)
                .and_then(|previous| tokens.get(previous))
                .is_some_and(|token| matches!(token.as_str(), "2" | "3"));
        if !axis && !version && !rig && !dimension {
            return None;
        }
        domain_alphanumeric_single = rig || dimension;
        if axis {
            let attached = index
                .checked_sub(1)
                .and_then(|previous| tokens.get(previous))
                .is_some_and(|token| is_strong_piece(token))
                || tokens
                    .get(index + 1)
                    .is_some_and(|token| is_strong_piece(token));
            if !attached || separated {
                return None;
            }
        }
        if stripped_leading_separator
            && tokens
                .first()
                .is_some_and(|token| classify_piece(token) == Some(TokenClass::Single))
        {
            return None;
        }
    }

    let single_acronym = alphabetic == 1 && acronyms == 1;
    let acronym_with_domain_tag =
        alphabetic == 2 && acronyms == 1 && singles == 1 && domain_alphanumeric_single;
    if strong == 0 && !single_acronym && !acronym_with_domain_tag {
        return None;
    }

    Some(SanitizedName {
        original,
        tokens,
        separated,
    })
}

/// Removes salvageable outer noise and rejects repeated internal separators.
fn clean_outer(input: &str) -> Option<(String, bool, bool)> {
    let bytes = input.as_bytes();
    let mut start = 0_usize;
    while start < bytes.len() && !bytes[start].is_ascii_alphanumeric() {
        start += 1;
    }
    let mut end = bytes.len();
    while end > start && !bytes[end - 1].is_ascii_alphanumeric() {
        end -= 1;
    }
    if start == end {
        return None;
    }

    let mut stripped_leading_separator = start > 0 && is_separator_byte(bytes[start - 1]);
    let mut core = &input[start..end];

    let mut digit_prefix = 0_usize;
    while digit_prefix < core.len() && core.as_bytes()[digit_prefix].is_ascii_digit() {
        digit_prefix += 1;
    }
    if (1..=MAX_DIGIT_RUN).contains(&digit_prefix)
        && digit_prefix < core.len()
        && is_separator_byte(core.as_bytes()[digit_prefix])
    {
        let mut rest = digit_prefix;
        while rest < core.len() && is_separator_byte(core.as_bytes()[rest]) {
            rest += 1;
        }
        if rest < core.len() {
            core = &core[rest..];
            stripped_leading_separator = true;
        }
    }

    if core
        .as_bytes()
        .windows(2)
        .any(|pair| is_separator_byte(pair[0]) && is_separator_byte(pair[1]))
    {
        return None;
    }

    let cleaned = core.trim_matches(is_separator).to_owned();
    if cleaned.is_empty() {
        return None;
    }
    let separated = cleaned.chars().any(is_separator);
    Some((cleaned, separated, stripped_leading_separator))
}

fn classify_piece(token: &str) -> Option<TokenClass> {
    if is_ascii_digits(token) {
        return Some(TokenClass::Digits);
    }
    let lower = token.to_ascii_lowercase();
    if token.len() == 1 && token.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return Some(TokenClass::Single);
    }
    if lexicon::is_connector(&lower) {
        return Some(TokenClass::Short);
    }
    if lexicon::is_acronym(&lower) {
        return Some(TokenClass::Acronym);
    }
    if lexicon::is_word(&lower) {
        return Some(if token.len() >= 3 {
            TokenClass::Strong
        } else {
            TokenClass::Short
        });
    }
    None
}

fn is_strong_piece(token: &str) -> bool {
    token.len() >= 4 && classify_piece(token) == Some(TokenClass::Strong)
}

fn is_rig_digit(tokens: &[String], index: usize) -> bool {
    matches!(tokens[index].as_str(), "6" | "15")
        && index
            .checked_sub(1)
            .and_then(|previous| tokens.get(previous))
            .is_some_and(|token| token.eq_ignore_ascii_case("r"))
}

fn is_dimension_digit(tokens: &[String], index: usize) -> bool {
    matches!(tokens[index].as_str(), "2" | "3")
        && tokens
            .get(index + 1)
            .is_some_and(|token| token.eq_ignore_ascii_case("d"))
}

const REJECTED_PROPER_ABBREVIATIONS: &[&str] = &[
    "anim",
    "anims",
    "args",
    "avalible",
    "btns",
    "cams",
    "cfgs",
    "char",
    "chars",
    "cmds",
    "controler",
    "curr",
    "elem",
    "elems",
    "func",
    "funcs",
    "hums",
    "inst",
    "mags",
    "misc",
    "objs",
    "param",
    "params",
    "plrs",
    "prev",
    "prop",
    "props",
    "temp",
    "trans",
    "util",
    "utils",
    "vals",
    "vars",
];

fn is_delimited_proper_piece(token: &str, separated: bool) -> bool {
    if !(4..=16).contains(&token.len()) || !is_alpha_token(token) {
        return false;
    }
    let bytes = token.as_bytes();
    if bytes.iter().all(u8::is_ascii_uppercase) {
        return false;
    }
    let title_case =
        bytes[0].is_ascii_uppercase() && bytes[1..].iter().all(u8::is_ascii_lowercase);
    let all_lower = bytes.iter().all(u8::is_ascii_lowercase);
    if !title_case && !(separated && all_lower) {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    if REJECTED_PROPER_ABBREVIATIONS.contains(&lower.as_str()) {
        return false;
    }
    let lower_bytes = lower.as_bytes();
    if !lower_bytes
        .iter()
        .any(|byte| matches!(byte, b'a' | b'e' | b'i' | b'o' | b'u'))
    {
        return false;
    }
    let mut consonants = 0_usize;
    let mut vowels = 0_usize;
    for &byte in lower_bytes {
        if matches!(byte, b'a' | b'e' | b'i' | b'o' | b'u') {
            vowels += 1;
            consonants = 0;
            if vowels >= 4 {
                return false;
            }
        } else if byte == b'y' {
            vowels = 0;
            consonants = 0;
        } else {
            consonants += 1;
            vowels = 0;
            if consonants >= 4 {
                return false;
            }
        }
    }
    true
}

/// Splits case boundaries, spaces, underscores and hyphens into words.
///
/// This is a pure boundary splitter; evidence checks stay in [`inspect`].
pub(crate) fn tokenize(input: &str) -> Vec<String> {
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

fn is_ascii_digits(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_alpha_token(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn is_separator(character: char) -> bool {
    matches!(character, ' ' | '_' | '-')
}

fn is_separator_byte(byte: u8) -> bool {
    matches!(byte, b' ' | b'_' | b'-')
}

fn has_decompiler_marker(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    lower.starts_with("l_") && lower.as_bytes().get(2).is_some_and(u8::is_ascii_digit)
}

fn is_engine_internal(input: &str) -> bool {
    let normalized: String = input
        .bytes()
        .filter(|byte| byte.is_ascii_alphanumeric())
        .map(|byte| char::from(byte.to_ascii_lowercase()))
        .collect();
    if input.to_ascii_lowercase().starts_with("lua") {
        let rest = &input[3..];
        if rest.starts_with('_') {
            return true;
        }
        if let Some(first) = rest.chars().next() {
            if first.is_ascii_uppercase()
                && (rest.len() == 1 || rest.as_bytes().get(1) == Some(&b'_'))
            {
                return true;
            }
        }
    }
    matches!(
        normalized.as_str(),
        "tvalue"
            | "callinfo"
            | "gcobject"
            | "lclosure"
            | "cclosure"
            | "upval"
            | "upvalue"
            | "opcode"
            | "bytecode"
            | "luastate"
            | "luanumber"
            | "luainteger"
            | "tstring"
            | "udata"
            | "stkid"
            | "newstate"
    )
}

fn is_hex_hash(segment: &str) -> bool {
    let mut compact_len = 0_usize;
    let mut digits = 0_usize;
    let mut piece_len = 0_usize;
    let mut max_piece_len = 0_usize;
    let mut has_separator = false;

    for byte in segment.bytes() {
        match byte {
            b' ' | b'_' | b'-' => {
                has_separator = true;
                max_piece_len = max_piece_len.max(piece_len);
                piece_len = 0;
            }
            byte if byte.is_ascii_digit() => {
                compact_len += 1;
                digits += 1;
                piece_len += 1;
            }
            byte if matches!(byte.to_ascii_lowercase(), b'a'..=b'f') => {
                compact_len += 1;
                piece_len += 1;
            }
            _ => return false,
        }
    }
    max_piece_len = max_piece_len.max(piece_len);

    if compact_len < 6 || digits < 2 {
        return false;
    }
    if has_separator {
        compact_len >= 8 && max_piece_len < 6
    } else {
        true
    }
}

fn has_alternating_hash(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() >= 8
        && bytes
            .windows(2)
            .filter(|pair| pair[0].is_ascii_digit() != pair[1].is_ascii_digit())
            .count()
            >= 4
}

fn has_confusable_barcode(segment: &str) -> bool {
    let mut confusable = 0_usize;
    let mut families = 0_u8;
    for byte in segment.to_ascii_lowercase().bytes() {
        let family = match byte {
            b'i' => 1,
            b'l' => 2,
            b'o' => 4,
            b'1' => 8,
            b'0' => 16,
            _ => continue,
        };
        confusable += 1;
        families |= family;
    }
    segment.len() >= 6 && confusable * 5 >= segment.len() * 4 && families.count_ones() <= 2
}

fn is_hex_word(token: &str) -> bool {
    token.len() >= 8
        && token
            .bytes()
            .all(|byte| matches!(byte.to_ascii_lowercase(), b'a'..=b'f'))
}

fn has_repeated_shape(token: &str) -> bool {
    let bytes = token.as_bytes();

    let mut run = 1_usize;
    for pair in bytes.windows(2) {
        if pair[0] == pair[1] {
            run += 1;
            if run >= 5 {
                return true;
            }
        } else {
            run = 1;
        }
    }

    if bytes.len() >= 8 {
        for unit in 1..=bytes.len() / 3 {
            if bytes.len().is_multiple_of(unit)
                && bytes
                    .chunks_exact(unit)
                    .all(|chunk| chunk == &bytes[..unit])
            {
                return true;
            }
        }
    }

    false
}

fn has_keyboard_row(token: &str) -> bool {
    let bytes = token.as_bytes();
    KEYBOARD_ROWS.iter().any(|row| {
        row.as_bytes()
            .windows(ROW_MIN)
            .any(|window| bytes.windows(ROW_MIN).any(|candidate| candidate == window))
    })
}

fn has_alphabet_run(token: &str) -> bool {
    let bytes = token.as_bytes();
    ALPHABET_FORWARD
        .as_bytes()
        .windows(ALPHABET_MIN)
        .chain(ALPHABET_REVERSE.as_bytes().windows(ALPHABET_MIN))
        .any(|window| {
            bytes
                .windows(ALPHABET_MIN)
                .any(|candidate| candidate == window)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibrated_words_do_not_unlock_unrelated_spans() {
        for rejected in [
            "neckqq",
            "shoulderqq",
            "hipqq",
            "terrainqq",
            "shirtqq",
            "configurationqq",
            "gripqq",
            "leaderstatsqq",
            "thumbnailqq",
            "frameworkqq",
            "libraryqq",
            "leftshirt",
            "righthipqq",
        ] {
            assert!(inspect(rejected).is_none(), "`{rejected}` must fail closed");
        }
    }

    #[test]
    fn calibrated_words_keep_fuzz_lengths_single_token_or_closed() {
        for word in [
            "neck",
            "shoulder",
            "hip",
            "terrain",
            "shirt",
            "configuration",
            "grip",
            "leaderstats",
            "thumbnail",
            "framework",
            "library",
        ] {
            for length in 3_usize..=16 {
                let mut candidate = word.to_owned();
                candidate.extend(std::iter::repeat_n(
                    'q',
                    length.saturating_sub(candidate.len()),
                ));
                candidate.truncate(length);
                if let Some(name) = inspect(&candidate) {
                    assert!(
                        name.tokens.len() <= 1,
                        "`{candidate}` leaked a multi-token split: {:?}",
                        name.tokens
                    );
                }
            }
        }
    }

    #[test]
    fn tokenizes_case_and_separators() {
        assert_eq!(
            tokenize("UIListLayout"),
            vec!["UI".to_owned(), "List".to_owned(), "Layout".to_owned()]
        );
        assert_eq!(tokenize("CFrame"), vec!["C".to_owned(), "Frame".to_owned()]);
        assert_eq!(
            tokenize("humanoid_WalkSpeed"),
            vec!["humanoid".to_owned(), "Walk".to_owned(), "Speed".to_owned()]
        );
        assert_eq!(
            tokenize("A-Chassis Tune"),
            vec!["A".to_owned(), "Chassis".to_owned(), "Tune".to_owned()]
        );
        assert!(inspect("humanoid.WalkSpeed").is_none());
    }

    #[test]
    fn accepts_clean_real_world_identifiers() {
        for accepted in [
            "MaxHealth",
            "maxhealth",
            "powertype",
            "playontouchedsound",
            "Chassis Tune",
            "math_helpers",
            "UIListLayout",
            "Vector3",
            "Color3",
            "Inventory_v2",
            "myModule_helper",
            "my_player",
            "WalkSpeed",
            "PlayerScripts",
            "HumanoidRootPart",
            "ReplicatedStorage",
            "FindFirstChild",
            "CurrentCamera",
            "DataStoreService",
            "UserInputService",
            "ScreenGui",
            "NoClip",
            "Gizmo",
            "goodbye",
            "property",
            "id",
            "hp",
            "ui",
            "bunchofwords",
            "Left Arm",
            "ID",
            "SDK",
            "RGB",
            "HTTP",
            "Facade_12",
            "Decade_12",
            "POWERTYPE",
            "POWERTYPE_HEALTH",
            "MaxWidth",
            "fromRGB",
            "Snowflake",
            "Rebirths",
            "Skyboxes",
            "Hitboxes",
            "WEEKDAYS",
            "xOffset",
            "yOffset",
            "AskToJoin",
            "VoxelSize",
            "OffsetData1",
            "maxwidth",
            "yoffset",
            "tabwidth",
            "utfbyte",
            "fromhex",
            "skyboxes",
            "hitboxes",
            "weekdays",
            "xoffset",
            "offsetx",
            "HITBOXES",
            "XOFFSET",
            "maxFuel",
            "maxSizePixelX",
            "PartGizmo",
            "JukeBox",
            "TextBoxFake",
            "skyboxes1",
            "weekdays2",
            "leftknee0",
            "onKeyUp",
            "getById",
            "addToUi",
            "goToUIView",
            "setToIDMap",
            "ToolkitCI",
            "Part2Mesh",
            "V2Engine",
            "FindPartsInRegion3WithWhiteList",
            "Neck",
            "Right Shoulder",
            "Left Hip",
            "Terrain",
            "Shirt",
            "Configuration",
            "Grip",
            "leaderstats",
            "Thumbnail",
            "Framework",
            "Library",
            "rightshoulder",
            "leftshoulder",
            "toolgrip",
            "workspaceterrain",
            "[Inventory]",
            "_PlayOnTouchedSound",
            "1 - Equalizer",
            "fromClient-",
            "[Private Building Areas]",
        ] {
            assert!(inspect(accepted).is_some(), "`{accepted}` must pass");
        }
    }

    #[test]
    fn calibrated_corpus_words_are_clean_vocabulary_tokens() {
        for word in [
            "neck",
            "shoulder",
            "hip",
            "terrain",
            "shirt",
            "configuration",
            "grip",
            "leaderstats",
            "thumbnail",
            "framework",
            "library",
        ] {
            let name = inspect(word).unwrap_or_else(|| panic!("`{word}` must sanitize"));
            assert_eq!(name.tokens, vec![word.to_owned()], "`{word}`");
            assert!(lexicon::is_word(word), "`{word}` must be a curated word");
        }
        for (input, tokens) in [
            ("Neck", vec!["Neck"]),
            ("Right Shoulder", vec!["Right", "Shoulder"]),
            ("Left Hip", vec!["Left", "Hip"]),
            ("Terrain", vec!["Terrain"]),
            ("Shirt", vec!["Shirt"]),
            ("Configuration", vec!["Configuration"]),
            ("Grip", vec!["Grip"]),
            ("leaderstats", vec!["leaderstats"]),
            ("Thumbnail", vec!["Thumbnail"]),
            ("Framework", vec!["Framework"]),
            ("Library", vec!["Library"]),
        ] {
            let name = inspect(input).unwrap_or_else(|| panic!("`{input}` must sanitize"));
            assert_eq!(name.tokens, tokens, "`{input}`");
        }
    }

    #[test]
    fn accepts_held_out_corpus_identifiers() {
        for accepted in [
            "EMPTY_VECTOR",
            "TERMINATION_TIME",
            "Character_Primary",
            "Cargo_Drop_initiator",
            "VERSION_OFFSET",
            "MAX_POOL_SIZE",
            "ENABLE_POOLING",
            "CULL_CFRAME",
            "VARIABLE_LENGTH_OFFSET",
            "USERID_SIZE",
            "TARGET_VECTOR",
            "SIZE_TARGET_CLAMPED",
            "REKEY_THRESHOLD",
            "Pen_Part",
            "Pen_Mesh",
            "PART_SIZE_OFFSET",
            "PART_SURFACES_OFFSET",
            "PART_META_SIZE",
        ] {
            assert!(inspect(accepted).is_some(), "`{accepted}` must pass");
        }
    }

    #[test]
    fn rejects_structural_failures() {
        for rejected in [
            "",
            "   ",
            "!!!",
            "1",
            "A",
            "v2",
            "v12",
            "q1",
            "1Part",
            "123Part",
            "_KNoClip",
            "__sb_source",
            "ReactFiber.new",
            "humanoid.WalkSpeed",
            "<module>",
            "a--b",
            "a  b",
            "SCP-079_1",
            "L_16_forvar2",
            "C7A2",
            "xray",
            "XRAY",
            "theman",
            "btype",
            "AK-47",
            "BTYPE_FIXED_HUFFMAN",
            "newMagC0",
            "numhits",
            "avgpool",
            "strbyte",
            "foffset",
            "cmdArgs",
            "SubmitBtn",
            "ownedUGC",
            "fullGodFF",
            "OGCamCF",
            "SetNWBool",
            "DBMHudMap",
            "EulerHLLC",
            "HLLC",
            "ShowXRAYMap",
            "invSqrt",
            "msWidth",
            "fromTryFn",
            "axisAsVec3",
            "params",
            "MQ_Singleton",
            "YZ_RATIO",
            "Part2Mesh3Part4",
            "goToOnUpHealth",
            "qHealth",
            "xoffsetx",
            "ofthe",
            "theof",
            "QPlayer",
            "KHealth",
            "Z4Part",
            "_Part_Q",
            "F_CustomAvatar",
            "my--player",
            "my__player",
            "max___health",
            "skyhat",
            "baggod",
            "eatpow",
            "goplay",
            "bor",
            "uid",
            "CFrame",
            "ffi",
            "LuaJIT",
            "luajit",
            "foo",
            "obby",
            "countlz",
            "dofile",
            "gmatch",
            "gsub",
            "pcall",
            "lshift",
            "rshift",
            "stderr",
            "stdin",
            "stdout",
            "tostring",
            "unpack",
            "uibag",
            "xbag",
            "ysky",
            "uihat",
            "onbag",
            "Variaveis",
            "Yelp",
            "Util",
            "Args",
            "WsBVisible",
            "XtpConfig",
            "yknee",
        ] {
            assert!(inspect(rejected).is_none(), "`{rejected}` must be rejected");
        }

        assert!(inspect(&"a".repeat(MAX_LENGTH + 1)).is_none());
        assert!(inspect("admin\u{200b}").is_none());
        assert!(inspect("аdmin").is_none());
        assert!(inspect("ｆａｋｅ").is_none());
    }

    #[test]
    fn rejects_hashes_obfuscation_and_mashes() {
        for rejected in [
            "acb227",
            "cafe42",
            "dead01",
            "deadbeef",
            "deadbeef01",
            "feedface",
            "CAFEBABE",
            "a1b2c3d4e5",
            "f0e1d2c3b4a5",
            "ab12cd34ef56",
            "c3f9a7b1d8e2",
            "9f86d081",
            "a3f9-b2c1",
            "9f86_d081",
            "f47ac10b-58cc-4372-a567-0e02b2c3d479",
            "adm1n",
            "passw0rd",
            "m0dul3",
            "lIl1IO0o",
            "IlIlIlIl",
            "lIlIlIlI",
            "lIIllIlI",
            "iLLLiLii",
            "OoOoOo",
            "SynapseXen_IlIiIliIIi",
            "qwertyuiop",
            "asdfghjkl",
            "zxcvbnm",
            "QWERTYUIOP",
            "aaaaaaaaaaaa",
            "abcabcabcabc",
            "testtesttest",
            "SomethingHellohellohello",
            "abcdef",
            "abcdefghijklmnopqrstuvwxyz",
            "faiwtlwexu",
            "FaiwtLwexu",
            "XkqzVmpq",
            "RealXQZV",
            "DataXQZVBar",
            "aBDataC",
            "dGVzdGluZzEyMw",
            "bkdfghpmtr",
            "asfgtqwafazfyiur",
            "fbihfqebfq",
            "mnbvcxz",
            "qazwsxedc",
            "vbnmqwer",
            "wjqkvbxz",
            "qzxwqzxw",
            "plr",
            "hum",
            "controler",
            "CPPCLS",
            "SNDMSG",
            "LPCSTR",
            "luaL_newstate",
            "luaK",
            "TValue",
            "CallInfo",
            "GCObject",
            "LClosure",
            "UpVal",
            "OpCode",
            "lua_State",
            "cqueues",
            "coxpcall",
            "ioFlXFndrInfo",
            "DMEcalPreshowerDigis",
        ] {
            assert!(inspect(rejected).is_none(), "`{rejected}` must be rejected");
        }
    }

    #[test]
    fn direct_obfuscation_helpers_are_sound() {
        assert!(is_hex_hash("cafe42"));
        assert!(is_hex_hash("dead01"));
        assert!(is_hex_hash("a3f9-b2c1"));
        assert!(is_hex_hash("9f86_d081"));
        assert!(!is_hex_hash("a3f9"));
        assert!(!is_hex_hash("Facade"));
        assert!(!is_hex_hash("Facade_12"));
        assert!(!is_hex_hash("Decade_12"));
        assert!(!is_hex_hash("object"));
        assert!(has_confusable_barcode("ilililil"));
        assert!(has_confusable_barcode("illlilii"));
        assert!(!has_confusable_barcode("lollipop"));
        assert!(!has_keyboard_row("powertype"));
        assert!(has_keyboard_row("qwertyuiop"));
        assert!(has_repeated_shape("hellohellohello"));
        assert!(has_repeated_shape("hellohellohellohello"));
        assert!(is_engine_internal("luaK"));
        assert!(is_engine_internal("luaL_newstate"));
        assert!(is_engine_internal("TValue"));
        assert!(is_engine_internal("newstate"));
        assert!(!is_engine_internal("LuaJIT"));
        assert!(has_decompiler_marker("L_16_forvar2"));
        assert!(!has_decompiler_marker("LuaJIT"));
    }

    #[test]
    fn sanitization_is_decoupled_from_ast_and_semantics() {
        let name = inspect("MaxHealth").expect("plain string must sanitize");
        assert_eq!(name.tokens, vec!["Max".to_owned(), "Health".to_owned()]);
        let name = inspect("maxhealth").expect("concatenated words must sanitize");
        assert_eq!(name.tokens, vec!["max".to_owned(), "health".to_owned()]);
        assert!(inspect("plr").is_none());
    }

    #[test]
    fn metadata_records_tokens_and_separator_style() {
        assert!(
            inspect("A-Chassis Tune").is_none(),
            "an arbitrary single-letter prefix must fail closed"
        );
        let name = inspect("Chassis Tune").expect("compound must pass");
        assert_eq!(name.original, "Chassis Tune");
        assert!(name.separated);
        assert_eq!(name.tokens, vec!["Chassis".to_owned(), "Tune".to_owned()]);
        assert!(
            inspect("my--player").is_none(),
            "internal repeated separators must fail closed"
        );

        let name = inspect("  MaxHealth  ").expect("trimmed input must pass");
        assert_eq!(name.original, "MaxHealth");
        assert!(!name.separated);

        let name = inspect("my_player").expect("separated input must pass");
        assert!(name.separated);
        assert_eq!(name.tokens, vec!["my".to_owned(), "player".to_owned()]);

        let name = inspect("[Private Building Areas]").expect("brackets must clean");
        assert_eq!(name.original, "Private Building Areas");
        assert_eq!(
            name.tokens,
            vec![
                "Private".to_owned(),
                "Building".to_owned(),
                "Areas".to_owned()
            ]
        );

        let name = inspect("1 - Equalizer").expect("outer prefix must clean");
        assert_eq!(name.original, "Equalizer");
        assert_eq!(name.tokens, vec!["Equalizer".to_owned()]);
    }

    fn next_random(state: &mut u64) -> u64 {
        let mut value = *state;
        value ^= value >> 12;
        value ^= value << 25;
        value ^= value >> 27;
        *state = value;
        value.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn make_random(state: &mut u64, alphabet: &[u8], min: usize, max: usize) -> String {
        let length = min + (next_random(state) as usize % (max - min + 1));
        (0..length)
            .map(|_| char::from(alphabet[next_random(state) as usize % alphabet.len()]))
            .collect()
    }

    #[test]
    fn random_and_mixed_strings_including_w_y_have_zero_multi_token_leaks() {
        let mut state = 0x1234_5678_9abc_def0_u64;
        let lower_alphabet = b"abcdefghijklmnopqrstuvwxyz";
        let mixed_alphabet = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let digit_alphabet = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        let consonant_alphabet = b"bcdfghjklmnpqrstvwxyz";
        let barcode_alphabet = b"il";
        let hex_alphabet = b"0123456789abcdef";
        let noisy_alphabet = b"aeioubcdfgklmnprstvwyz";

        for length in 3..=16 {
            for _ in 0..250 {
                for candidate in [
                    make_random(&mut state, lower_alphabet, length, length),
                    make_random(&mut state, mixed_alphabet, length, length),
                    make_random(&mut state, digit_alphabet, length, length),
                ] {
                    if candidate.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                        continue;
                    }
                    if let Some(name) = inspect(&candidate) {
                        let words = name
                            .tokens
                            .iter()
                            .filter(|token| !is_ascii_digits(token))
                            .count();
                        assert_eq!(
                            words, 1,
                            "random candidate `{candidate}` leaked a multi-word split {:?}",
                            name.tokens
                        );
                    }
                }

                let mut candidate = String::from("9");
                candidate.push_str(&make_random(&mut state, digit_alphabet, length, length));
                assert!(
                    inspect(&candidate).is_none(),
                    "leading-digit candidate `{candidate}` must fail closed"
                );

                let mut candidate = make_random(&mut state, lower_alphabet, length, length);
                candidate.insert(1, '+');
                assert!(
                    inspect(&candidate).is_none(),
                    "base64-like candidate `{candidate}` must fail closed"
                );

                let candidate = make_random(&mut state, consonant_alphabet, length, length);
                if let Some(name) = inspect(&candidate) {
                    assert_eq!(
                        name.tokens.len(),
                        1,
                        "consonant candidate `{candidate}` leaked a split {:?}",
                        name.tokens
                    );
                    assert!(
                        lexicon::is_word(&candidate)
                            || lexicon::is_acronym(&candidate)
                            || lexicon::is_connector(&candidate),
                        "consonant candidate `{candidate}` must fail closed unless it is a \
                         curated vocabulary entry"
                    );
                }

                if length >= 6 {
                    let candidate = make_random(&mut state, barcode_alphabet, length, length);
                    assert!(
                        inspect(&candidate).is_none(),
                        "barcode candidate `{candidate}` must fail closed"
                    );
                }

                if length >= 8 {
                    let mut candidate = make_random(&mut state, hex_alphabet, length, length);
                    candidate.replace_range(..2, "01");
                    assert!(
                        inspect(&candidate).is_none(),
                        "hex candidate `{candidate}` must fail closed"
                    );
                }

                let left = make_random(&mut state, noisy_alphabet, 2, 4);
                let right = make_random(&mut state, noisy_alphabet, 2, 4);
                let noise = format!("{left}{right}");
                if let Some(name) = inspect(&noise) {
                    assert_eq!(
                        name.tokens.len(),
                        1,
                        "noisy vowel+consonant pair `{noise}` leaked a split {:?}",
                        name.tokens
                    );
                }
            }
        }
    }

    #[test]
    fn unknown_title_case_words_are_not_split_at_lowercase_seams() {
        for accepted in [
            "Highlight",
            "Cooldown",
            "FootstepSounds",
            "Footsteps",
            "DropdownButton",
            "CheckpointEvent",
            "Autocomplete",
            "PropertiesFrame",
            "Utilities",
            "ChatSettings",
            "ChatConstants",
            "SeatWeld",
            "RootJoint",
            "ReplicaController",
            "AcrylicFrame",
            "Quit",
            "Bolt",
            "Knife",
            "Swing",
        ] {
            assert!(inspect(accepted).is_some(), "`{accepted}` must pass");
        }
        for rejected in [
            "Moonlight",
            "Starlight",
            "Sunbeam",
            "Sidewalk",
            "Overtime",
            "Backfire",
            "Bookmark",
        ] {
            assert!(
                inspect(rejected).is_none(),
                "unknown TitleCase `{rejected}` must fail closed instead of splitting"
            );
        }
    }

    #[test]
    fn domain_alphanumeric_tokens_and_delimited_proper_names_work_and_fail_closed() {
        for accepted in [
            "R15Slash",
            "R15Lunge",
            "SitR15",
            "R15SideSwipe",
            "R15Crouch",
            "R6Camera",
            "R6Rig",
            "Map3D",
            "Camera2D",
            "Gui3D",
            "Jeff_Laugh",
            "Jeff_Scene_Sound1",
            "Jeff_Step",
            "jeff_laugh",
            "RakeTheme",
            "Haoshoku Sound",
            "ClassicCamera",
            "BasePlate",
            "PadlockHint",
            "Mochi_Skill_List",
            "MysterySound",
        ] {
            assert!(inspect(accepted).is_some(), "`{accepted}` must pass");
        }
        for rejected in [
            "g33",
            "a12",
            "R12Slash",
            "R1Part",
            "Map4D",
            "Map3E",
            "R15",
            "R6",
            "3DMap",
            "Jeff",
            "Rake",
            "Jeff_1",
            "Jeff_UI",
            "Jeff_To",
            "Jeff_Susto2",
            "A_Jeff_Laugh",
            "CurveUtil",
            "UtilButton",
            "MagOut",
            "CamPart",
            "PosData",
            "ParamsFrame",
            "ControlerScript",
            "BrrrSound",
            "AstrngSound",
            "AeiouSound",
            "Jeff1Sound",
        ] {
            assert!(inspect(rejected).is_none(), "`{rejected}` must fail closed");
        }
    }
}
