//! Pure candidate-string sanitization and tokenization.
//!
//! The heuristic matchers extract raw strings from AST nodes. This module is
//! the only place that judges those strings. It takes `&str` and returns a
//! [`SanitizedName`]; it never inspects an AST, a semantic model, a module
//! resolver, or a dialect. The pipeline fast-fails obfuscated shapes, strips
//! separators, splits case and digit boundaries, then requires every remaining
//! piece to be evidenced by the curated [`lexicon`](super::lexicon).
//!
//! Doubt fails closed: an unknown piece, an internal digit token, an unanchored
//! acronym, or an ambiguous short mash returns `None` instead of a guess.

use super::lexicon;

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
    Unindexed,
    Digits,
}

/// Validates `input` and tokenizes it, or fails closed.
///
/// Clean identifiers such as `MaxHealth`, `AK-47`, `A-Chassis Tune`,
/// `Inventory_v2` and `math_helpers` pass. Hex, Base64, barcode, keyboard,
/// repeated, vowel-less and random-case mashes fail before formatting.
pub(crate) fn inspect(input: &str) -> Option<SanitizedName> {
    let original = input.trim();
    if original.is_empty() || !original.is_ascii() || original.len() > MAX_LENGTH {
        return None;
    }

    let bytes = original.as_bytes();
    let first = *bytes.first()?;
    let last = *bytes.last()?;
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
    let mut separated = false;
    for &byte in bytes {
        if byte.is_ascii_alphabetic() {
            letters += 1;
            digit_run = 0;
            previous_separator = false;
        } else if byte.is_ascii_digit() {
            digits += 1;
            digit_run += 1;
            max_digit_run = max_digit_run.max(digit_run);
            previous_separator = false;
        } else if matches!(byte, b' ' | b'_' | b'-') {
            digit_run = 0;
            if previous_separator {
                return None;
            }
            previous_separator = true;
            separated = true;
        } else {
            return None;
        }
    }

    if letters < MIN_LETTERS || max_digit_run > MAX_DIGIT_RUN || digits > letters {
        return None;
    }
    if is_engine_internal(original) || has_decompiler_marker(original) {
        return None;
    }

    let lower = original.to_ascii_lowercase();
    if is_hex_hash(original)
        || has_alternating_hash(original)
        || has_confusable_barcode(&lower)
        || has_repeated_shape(&lower)
        || has_keyboard_row(&lower)
        || has_alphabet_run(&lower)
    {
        return None;
    }

    let mut tokens = Vec::new();
    let mut start = 0_usize;
    for (index, byte) in bytes.iter().copied().enumerate() {
        if matches!(byte, b' ' | b'_' | b'-') {
            if start < index {
                tokens.extend(tokenize(&original[start..index]));
            }
            start = index + 1;
        }
    }
    if start < original.len() {
        tokens.extend(tokenize(&original[start..]));
    }
    if tokens.is_empty() {
        return None;
    }
    if tokens[..tokens.len() - 1]
        .iter()
        .any(|token| is_ascii_digits(token))
    {
        return None;
    }

    let mut strong = 0_usize;
    let mut acronyms = 0_usize;
    let mut shorts = 0_usize;
    let mut singles = 0_usize;
    let mut unindexed = 0_usize;
    let mut alphabetic = 0_usize;
    for token in &tokens {
        let token_lower = token.to_ascii_lowercase();
        if !is_ascii_digits(token)
            && (has_repeated_shape(&token_lower)
                || has_keyboard_row(&token_lower)
                || has_alphabet_run(&token_lower)
                || has_confusable_barcode(&token_lower))
        {
            return None;
        }
        match classify(token)? {
            TokenClass::Digits => continue,
            TokenClass::Strong => strong += 1,
            TokenClass::Acronym => acronyms += 1,
            TokenClass::Short => shorts += 1,
            TokenClass::Single => singles += 1,
            TokenClass::Unindexed => {
                shorts += 1;
                unindexed += 1;
            }
        }
        alphabetic += 1;
    }

    if alphabetic == 0 {
        return None;
    }
    let single_acronym = alphabetic == 1 && acronyms == 1;
    if strong == 0 && !single_acronym {
        return None;
    }
    if shorts > 2 {
        return None;
    }
    if singles > 2 || (singles > 1 && strong < 2) {
        return None;
    }
    if unindexed > 0 && (shorts > 1 || singles > 0) {
        return None;
    }

    Some(SanitizedName {
        original: original.to_owned(),
        tokens,
        separated,
    })
}

/// Classifies one already-tokenized piece.
fn classify(token: &str) -> Option<TokenClass> {
    if is_ascii_digits(token) {
        return Some(TokenClass::Digits);
    }
    let lower = token.to_ascii_lowercase();
    if lexicon::is_denied(&lower) {
        return None;
    }
    if is_hex_word(&lower) {
        return None;
    }
    if token.len() == 1 && token.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return Some(TokenClass::Single);
    }
    if token.len() == 2 && lexicon::is_connector(&lower) {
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
    if token.bytes().all(|byte| byte.is_ascii_uppercase()) && lexicon::is_unindexed_acronym(token) {
        return Some(TokenClass::Unindexed);
    }
    if lexicon::is_segmentable(&lower) {
        return Some(TokenClass::Strong);
    }
    None
}

/// Splits case boundaries, spaces, underscores and hyphens into words.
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

fn is_ascii_digits(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_digit())
}

/// Rejects decompiler slot names such as `L_16_forvar2`.
fn has_decompiler_marker(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    lower.starts_with("l_") && lower.as_bytes().get(2).is_some_and(u8::is_ascii_digit)
}

/// Rejects normalized spellings that name Lua engine internals.
///
/// These are not part of the curated vocabulary and must not become variable
/// names merely because a case split happens to expose ordinary words.
fn is_engine_internal(input: &str) -> bool {
    let normalized: String = input
        .bytes()
        .filter(|byte| byte.is_ascii_alphanumeric())
        .map(|byte| char::from(byte.to_ascii_lowercase()))
        .collect();
    if normalized.len() == 4
        && normalized.starts_with("lua")
        && normalized.as_bytes()[3].is_ascii_alphabetic()
    {
        return true;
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
    )
}

/// Returns whether a segment is a compact hex hash such as `cafe42` or
/// `deadbeef01`.
///
/// Separator-split hashes also fail when they compact to at least eight
/// characters and every piece is shorter than six characters. Versioned words
/// keep a six-character word piece (`Facade_12`, `Decade_12`) and stay valid.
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

/// Returns whether alphanumeric classes alternate enough to form a hash.
fn has_alternating_hash(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() >= 8
        && bytes
            .windows(2)
            .filter(|pair| pair[0].is_ascii_digit() != pair[1].is_ascii_digit())
            .count()
            >= 4
}

/// Detects barcode/confusable segments such as `IlIlIlIl` or `OoOoOo`.
///
/// At least 80% of the segment must be drawn from two confusable families.
/// Ordinary words containing `i/l/o` (for example `lollipop`) use too many
/// distinct families and stay valid.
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
    fn accepts_clean_real_world_identifiers() {
        for accepted in [
            "MaxHealth",
            "math_helpers",
            "UIListLayout",
            "CFrame",
            "Vector3",
            "UDim2",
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
            "btn",
            "cfg",
            "txt",
            "id",
            "hp",
            "ui",
            "ffi",
            "lfs",
            "LuaJIT",
            "luajit",
            "bunchofwords",
            "AK-47",
            "A-Chassis Tune",
            "Left Arm",
            "ID",
            "SDK",
            "RGB",
            "HTTP",
            "Facade_12",
            "Decade_12",
            "powertype",
            "POWERTYPE",
            "POWERTYPE_HEALTH",
            "MaxWidth",
            "fromRGB",
            "Snowflake",
            "Rebirths",
            "Skyboxes",
            "Hitboxes",
            "WEEKDAYS",
            "BTYPE_FIXED_HUFFMAN",
            "xOffset",
            "yOffset",
            "invSqrt",
            "msWidth",
            "fromTryFn",
            "sortByKey",
            "AskToJoin",
            "SubmitBtn",
            "VoxelSize",
            "GetCVar",
            "OffsetData1",
            "axisAsVec3",
            "slowdown1",
            "newMagC0",
            "uniqueID2",
            "maxwidth",
            "yoffset",
            "tabwidth",
            "strbyte",
            "utfbyte",
            "numhits",
            "avgpool",
            "fromhex",
            "skyboxes",
            "hitboxes",
            "weekdays",
            "xoffset",
            "offsetx",
            "foffset",
            "HITBOXES",
            "XOFFSET",
            "cmdArgs",
            "maxFuel",
            "maxSizePixelX",
            "smImgOffset",
            "fpOffset",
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
            "ownedUGC",
            "newEOBrun",
            "fullGodFF",
            "OGCamCF",
            "SetNWBool",
            "DBMHudMap",
            "HybridCNNLong",
            "EulerHLLC",
            "HLLC",
            "ShowXRAYMap",
            "ToolkitCI",
            "XRAY",
        ] {
            assert!(inspect(accepted).is_some(), "`{accepted}` must pass");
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
            "MQ_Singleton",
            "MAX_POOL_SIZE",
            "F_CustomAvatar",
            "ENABLE_POOLING",
            "CULL_CFRAME",
            "YZ_RATIO",
            "VARIABLE_LENGTH_OFFSET",
            "USERID_SIZE",
            "TARGET_VECTOR",
            "SIZE_TARGET_CLAMPED",
            "SERVICE_PARAMS",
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
            "123Part",
            "_KNoClip",
            "__sb_source",
            "ReactFiber.new",
            "fromClient-",
            "a--b",
            "a  b",
            "SCP-079_1",
            "L_16_forvar2",
            "C7A2",
            "FindPartsInRegion3WithWhiteList",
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
        assert!(is_engine_internal("TValue"));
        assert!(!is_engine_internal("LuaJIT"));
        assert!(has_decompiler_marker("L_16_forvar2"));
        assert!(!has_decompiler_marker("LuaJIT"));
    }

    #[test]
    fn sanitization_is_decoupled_from_ast_and_semantics() {
        let name = inspect("MaxHealth").expect("plain string must sanitize");
        assert_eq!(name.tokens, vec!["Max".to_owned(), "Health".to_owned()]);
        assert!(inspect("plr").is_none());
    }

    #[test]
    fn metadata_records_tokens_and_separator_style() {
        let name = inspect("A-Chassis Tune").expect("compound must pass");
        assert_eq!(name.original, "A-Chassis Tune");
        assert!(name.separated);
        assert_eq!(
            name.tokens,
            vec!["A".to_owned(), "Chassis".to_owned(), "Tune".to_owned()]
        );

        let name = inspect("  MaxHealth  ").expect("trimmed input must pass");
        assert_eq!(name.original, "MaxHealth");
        assert!(!name.separated);

        let name = inspect("my_player").expect("separated input must pass");
        assert!(name.separated);
        assert_eq!(name.tokens, vec!["my".to_owned(), "player".to_owned()]);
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
    fn random_and_mixed_strings_are_rejected_with_zero_false_positives() {
        let mut state = 0x1234_5678_9abc_def0_u64;
        let lower_alphabet = b"abcdefghijklmnopqrstuvwxyz";
        let mixed_alphabet = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let base64_alphabet = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789+/";
        let consonant_alphabet = b"bcdfghjklmnpqrstvwxyz";

        for _ in 0..2_000 {
            for (alphabet, min, max) in [
                (lower_alphabet.as_slice(), 7, 12),
                (mixed_alphabet.as_slice(), 7, 16),
                (base64_alphabet.as_slice(), 8, 20),
                (consonant_alphabet.as_slice(), 7, 12),
            ] {
                let candidate = make_random(&mut state, alphabet, min, max);
                assert!(
                    inspect(&candidate).is_none(),
                    "random candidate `{candidate}` must fail closed"
                );
            }
        }
    }
}
