//! Curated single-vocabulary membership and scored n-gram decoding.
//!
//! This module is deliberately pure string logic: it has no AST, semantic,
//! module, or dialect dependency. Words, acronyms and connectors are stored in
//! a single sorted `VOCABULARY` table in [`lexicon_data`](super::lexicon_data).
//! Shorthand spellings, Lua/Luau stdlib runtime names, corpus slang, vendor
//! junk and decompiler markers are absent, so unknown spans fail closed.

use std::collections::HashMap;

use super::lexicon_data::{
    KIND_ACRONYM, KIND_CONNECTOR, KIND_WORD, STRONG_BIGRAMS, UNIGRAM_SCORES, VOCABULARY,
    VOCABULARY_KINDS,
};

#[inline]
fn lookup_exact(token: &str) -> Option<(u16, u8, i8)> {
    let index = VOCABULARY.binary_search(&token).ok()?;
    let rank = u16::try_from(index).ok()?;
    let kind = *VOCABULARY_KINDS.get(index)?;
    let score = *UNIGRAM_SCORES.get(index)?;
    Some((rank, kind, score))
}

/// Returns whether `token` is a short connector that may join two words.
pub(crate) fn is_connector(token: &str) -> bool {
    lookup_exact(token).is_some_and(|(_, kind, _)| kind == KIND_CONNECTOR)
}

/// Returns whether `token` is a curated, unambiguous acronym.
pub(crate) fn is_acronym(token: &str) -> bool {
    lookup_exact(token).is_some_and(|(_, kind, _)| kind == KIND_ACRONYM)
}

/// Returns the base word, vocabulary rank and unigram score for `token`.
///
/// Only plural, past-tense, progressive and adverb suffixes are recognized.
/// `controler` therefore stays unknown: `-er` is not accepted as a generic
/// agent-noun suffix, so typo spellings cannot become evidence.
fn canonical_word_entry(token: &str) -> Option<(&'static str, u16, i8)> {
    if token.len() < 2 || !token.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return None;
    }
    if let Some((rank, kind, score)) = lookup_exact(token) {
        if kind == KIND_WORD {
            return Some((VOCABULARY[usize::from(rank)], rank, score));
        }
        return None;
    }
    if let Some(stem) = token.strip_suffix("ies") {
        if stem.len() >= 2 {
            let mut singular = String::with_capacity(stem.len() + 1);
            singular.push_str(stem);
            singular.push('y');
            if let Some((rank, kind, score)) = lookup_exact(&singular) {
                if kind == KIND_WORD {
                    return Some((VOCABULARY[usize::from(rank)], rank, score));
                }
            }
        }
    }
    for suffix in ["s", "es", "ed", "ing", "ly"] {
        let Some(base) = token.strip_suffix(suffix) else {
            continue;
        };
        if base.len() < 3 {
            continue;
        }
        if let Some((rank, kind, score)) = lookup_exact(base) {
            if kind == KIND_WORD {
                return Some((VOCABULARY[usize::from(rank)], rank, score));
            }
        }
        if matches!(suffix, "es" | "ed" | "ing") {
            let mut with_e = String::with_capacity(base.len() + 1);
            with_e.push_str(base);
            with_e.push('e');
            if let Some((rank, kind, score)) = lookup_exact(&with_e) {
                if kind == KIND_WORD {
                    return Some((VOCABULARY[usize::from(rank)], rank, score));
                }
            }
        }
        if suffix == "es" {
            if let Some(singular) = base.strip_suffix('s').filter(|s| s.len() >= 3) {
                if let Some((rank, kind, score)) = lookup_exact(singular) {
                    if kind == KIND_WORD {
                        return Some((VOCABULARY[usize::from(rank)], rank, score));
                    }
                }
            }
        }
    }
    None
}

/// Returns whether `token` is a curated word or a regular inflection of one.
pub(crate) fn is_word(token: &str) -> bool {
    canonical_word_entry(token).is_some()
}

/// Decodes one case/digit-delimited token into vocabulary pieces.
///
/// An exact word, acronym, connector or single letter is returned unchanged so
/// the formatter can preserve its source spelling. Single TitleCase words that
/// are absent from the vocabulary fail closed rather than splitting at
/// lowercase seams. Otherwise an all-lowercase or all-uppercase token must be
/// a plausible concatenation of at least two pieces, at least one of which is
/// four characters or longer. Every piece must be vocabulary-backed, and a
/// multi-piece split must contain at least one calibrated strong bigram (or a
/// validated axis boundary against a strong four-letter word) and clear the
/// joint log-score bar. Uncovered spans return `None`.
pub(crate) fn decode(token: &str) -> Option<Vec<String>> {
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return None;
    }
    let lower = token.to_ascii_lowercase();
    if token.len() == 1 || is_word(&lower) || is_acronym(&lower) || is_connector(&lower) {
        return Some(vec![token.to_owned()]);
    }
    if token.len() < 4 || is_title_case(token) {
        return None;
    }
    segment(&lower)
}

fn is_title_case(token: &str) -> bool {
    let mut bytes = token.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_uppercase())
        && bytes.all(|byte| byte.is_ascii_lowercase())
}

fn segment(token: &str) -> Option<Vec<String>> {
    let mut memo = HashMap::new();
    let state = SearchState {
        pieces: 0,
        connectors: 0,
        singles: 0,
        longest: 0,
        previous: Previous::None,
        previous_strong: false,
        coherent: false,
    };
    let (score, pieces) = best_segment(token, 0, state, &mut memo)?;
    let denominator = i32::try_from(pieces.len() * 2 - 1).ok()?;
    (score >= MIN_AVERAGE_SCORE * denominator).then_some(pieces)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Previous {
    None,
    Boundary,
    Rank(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SearchState {
    pieces: usize,
    connectors: usize,
    singles: usize,
    longest: usize,
    previous: Previous,
    previous_strong: bool,
    coherent: bool,
}

type Memo = HashMap<(usize, SearchState), Option<(i32, Vec<String>)>>;

/// Quantized log-score for an unseen pair of vocabulary tokens.
const UNSEEN_BIGRAM_SCORE: i32 = -30;
/// Boundary score between an axis letter (`x`/`y`/`z`) and a strong word.
const NEUTRAL_BIGRAM_SCORE: i32 = -12;
/// Score for an axis/version single letter.
const SINGLE_LETTER_SCORE: i32 = -6;
/// Minimum unigram score required on a 4+-letter word attached to an axis letter.
const STRONG_AXIS_HOST_UNIGRAM: i32 = -14;
/// Minimum average score over unigram and transition terms (strictly > -20).
const MIN_AVERAGE_SCORE: i32 = -19;

fn entry_score_and_rank(token: &str) -> Option<(u16, i32)> {
    if token.len() < 2 || !token.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return None;
    }
    let lower = token.to_ascii_lowercase();
    if let Some((rank, _, score)) = lookup_exact(&lower) {
        return Some((rank, i32::from(score)));
    }
    canonical_word_entry(&lower).map(|(_, rank, score)| (rank, i32::from(score)))
}

fn transition_score(previous: u16, previous_strong: bool, current: Option<u16>) -> (i32, bool) {
    let Some(current) = current else {
        return (NEUTRAL_BIGRAM_SCORE, previous_strong);
    };
    if let Ok(index) =
        STRONG_BIGRAMS.binary_search_by(|&(left, right, _)| (left, right).cmp(&(previous, current)))
    {
        return (i32::from(STRONG_BIGRAMS[index].2), true);
    }
    (UNSEEN_BIGRAM_SCORE, false)
}

fn best_segment(
    token: &str,
    start: usize,
    state: SearchState,
    memo: &mut Memo,
) -> Option<(i32, Vec<String>)> {
    let key = (start, state);
    if let Some(cached) = memo.get(&key) {
        return cached.clone();
    }

    let length = token.len();
    let result = if start == length {
        if (2..=5).contains(&state.pieces) && state.longest >= 4 && state.coherent {
            Some((0, Vec::new()))
        } else {
            None
        }
    } else if state.pieces >= 5 {
        None
    } else {
        let mut best: Option<(i32, Vec<String>)> = None;
        for end in start + 1..=length {
            let piece = &token[start..end];
            let piece_len = piece.len();
            let (piece_score, next_connectors, next_singles, rank) = if piece_len == 1 {
                if !matches!(piece, "x" | "y" | "z")
                    || (start != 0 && end != length)
                    || state.singles > 0
                {
                    continue;
                }
                (
                    SINGLE_LETTER_SCORE,
                    state.connectors,
                    state.singles + 1,
                    None,
                )
            } else if is_connector(piece) {
                if piece_len != 2 || state.connectors > 0 || start == 0 || end == length {
                    continue;
                }
                let (rank, score) = entry_score_and_rank(piece)?;
                (score, state.connectors + 1, state.singles, Some(rank))
            } else if is_acronym(piece) || is_word(piece) {
                let (rank, score) = entry_score_and_rank(piece)?;
                (score, state.connectors, state.singles, Some(rank))
            } else {
                continue;
            };

            let strong_here = piece_len >= 4 && piece_score >= STRONG_AXIS_HOST_UNIGRAM;
            let (transition, coherent_here) = match state.previous {
                Previous::None => (0, false),
                Previous::Boundary => (NEUTRAL_BIGRAM_SCORE, strong_here),
                Previous::Rank(previous) => transition_score(previous, state.previous_strong, rank),
            };
            let next_previous = rank.map_or(Previous::Boundary, Previous::Rank);
            let next_state = SearchState {
                pieces: state.pieces + 1,
                connectors: next_connectors,
                singles: next_singles,
                longest: state.longest.max(piece_len),
                previous: next_previous,
                previous_strong: strong_here,
                coherent: state.coherent || coherent_here,
            };
            let Some((suffix_score, suffix)) = best_segment(token, end, next_state, memo) else {
                continue;
            };

            let score = piece_score + transition + suffix_score;
            let mut words = Vec::with_capacity(suffix.len() + 1);
            words.push(piece.to_owned());
            words.extend(suffix);
            let candidate = (score, words);
            if best
                .as_ref()
                .is_none_or(|current| segmentation_is_better(&candidate, current))
            {
                best = Some(candidate);
            }
        }
        best
    };

    memo.insert(key, result.clone());
    result
}

fn segmentation_is_better(candidate: &(i32, Vec<String>), current: &(i32, Vec<String>)) -> bool {
    let candidate_denominator = i32::try_from(candidate.1.len() * 2 - 1).unwrap_or(1);
    let current_denominator = i32::try_from(current.1.len() * 2 - 1).unwrap_or(1);
    let candidate_score = candidate.0 * current_denominator;
    let current_score = current.0 * candidate_denominator;
    candidate_score > current_score
        || (candidate_score == current_score
            && (candidate.1.len() < current.1.len()
                || (candidate.1.len() == current.1.len() && candidate.1 < current.1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_sorted_unique_and_above_floor() {
        assert!(VOCABULARY.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(VOCABULARY.len(), VOCABULARY_KINDS.len());
        assert_eq!(VOCABULARY.len(), UNIGRAM_SCORES.len());
        assert!(STRONG_BIGRAMS
            .windows(2)
            .all(|pair| (pair[0].0, pair[0].1) < (pair[1].0, pair[1].1)));
        assert!(
            STRONG_BIGRAMS.iter().all(|&(_, _, score)| score > -20),
            "weak -20 pairs must not populate STRONG_BIGRAMS"
        );
    }

    #[test]
    fn calibrated_corpus_words_have_bigram_evidence() {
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
            let index = u16::try_from(
                VOCABULARY
                    .binary_search(&word)
                    .unwrap_or_else(|_| panic!("`{word}` must be in VOCABULARY")),
            )
            .expect("the vocabulary index must fit in u16");
            assert!(
                STRONG_BIGRAMS
                    .iter()
                    .any(|&(left, right, score)| score > -20 && (left == index || right == index)),
                "`{word}` must have scored bigram evidence"
            );
        }
    }

    #[test]
    fn clean_words_inflections_and_purged_stdlib_slang_are_distinguished() {
        for word in [
            "health",
            "player",
            "humanoid",
            "boxes",
            "classes",
            "hits",
            "owned",
            "changing",
            "replicated",
            "slowly",
            "math",
            "helpers",
            "snowflake",
            "toolkit",
            "private",
            "equalizer",
            "building",
            "touched",
            "purchased",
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
            assert!(is_word(word), "`{word}` must be a curated word");
        }
        for rejected in [
            "plr",
            "hum",
            "controler",
            "fndr",
            "cppcls",
            "newstate",
            "avg",
            "btn",
            "cfg",
            "tmp",
            "val",
            "obj",
            "idx",
            "util",
            "param",
            "char",
            "cmd",
            "lfs",
            "abs",
            "bor",
            "uid",
            "ffi",
            "jit",
            "luajit",
            "countlz",
            "countrz",
            "dofile",
            "gmatch",
            "gsub",
            "pcall",
            "lshift",
            "rshift",
            "modf",
            "stderr",
            "stdin",
            "stdout",
            "tostring",
            "unpack",
            "foo",
            "obby",
            "len",
            "fmod",
            "foreach",
            "foreachi",
            "getenv",
            "getn",
            "loadfile",
            "loadlib",
            "maxn",
            "popen",
            "randomseed",
            "searchers",
            "searchpath",
            "setlocale",
            "setn",
            "tmpfile",
            "tmpname",
            "tobit",
            "tohex",
            "tointeger",
            "cpath",
            "difftime",
            "fromstring",
            "isfrozen",
            "packsize",
            "collectgarbage",
        ] {
            assert!(
                !is_word(rejected) && !is_acronym(rejected) && !is_connector(rejected),
                "`{rejected}` must stay purged from the vocabulary"
            );
        }
    }

    #[test]
    fn vocabulary_kinds_do_not_bypass_strong_bigrams() {
        let (ui_rank, _) = entry_score_and_rank("ui").expect("ui");
        let (bag_rank, _) = entry_score_and_rank("bag").expect("bag");
        let (on_rank, _) = entry_score_and_rank("on").expect("on");
        assert_eq!(
            transition_score(ui_rank, false, Some(bag_rank)),
            (UNSEEN_BIGRAM_SCORE, false)
        );
        assert_eq!(
            transition_score(on_rank, false, Some(bag_rank)),
            (UNSEEN_BIGRAM_SCORE, false)
        );
    }

    #[test]
    fn acronyms_are_curated_without_an_unindexed_fallback() {
        for acronym in [
            "ui", "id", "sdk", "rgb", "http", "vr", "fps", "npc", "sfx", "vfx",
        ] {
            assert!(is_acronym(acronym));
        }
        for removed in [
            "ak", "cf", "cvar", "dbm", "eo", "ff", "hllc", "nw", "og", "ugc", "xray",
        ] {
            assert!(!is_acronym(removed));
        }
    }

    #[test]
    fn decoding_edges_fail_closed() {
        assert_eq!(decode(""), None);
        assert_eq!(decode("a1"), None);
        assert_eq!(decode("ab"), None);
        assert_eq!(decode("x"), Some(vec!["x".to_owned()]));
        assert_eq!(decode("to"), Some(vec!["to".to_owned()]));
        assert_eq!(decode("ui"), Some(vec!["ui".to_owned()]));
        assert_eq!(decode("max"), Some(vec!["max".to_owned()]));
        assert_eq!(
            decode("maxhealthplayertypemap"),
            Some(
                ["max", "health", "player", "type", "map"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            )
        );
        assert!(decode("maxhealthplayertypemapfoo").is_none());
        for rejected in [
            "skyhat", "baggod", "eatpow", "goplay", "bor", "uid", "uibag", "uihat", "onbag",
            "xbag", "ysky", "yknee",
        ] {
            assert!(decode(rejected).is_none(), "`{rejected}` must fail closed");
        }
    }

    #[test]
    fn concatenated_words_split_into_their_pieces() {
        for (token, expected) in [
            ("maxhealth", vec!["max", "health"]),
            ("powertype", vec!["power", "type"]),
            ("playontouchedsound", vec!["play", "on", "touched", "sound"]),
            ("fromhex", vec!["from", "hex"]),
            ("tabwidth", vec!["tab", "width"]),
            ("xoffset", vec!["x", "offset"]),
            ("offsetx", vec!["offset", "x"]),
            ("yoffset", vec!["y", "offset"]),
            ("bunchofwords", vec!["bunch", "of", "words"]),
            ("slowdown", vec!["slow", "down"]),
            ("leftknee", vec!["left", "knee"]),
            ("rightshoulder", vec!["right", "shoulder"]),
            ("leftshoulder", vec!["left", "shoulder"]),
            ("righthip", vec!["right", "hip"]),
            ("lefthip", vec!["left", "hip"]),
            ("toolgrip", vec!["tool", "grip"]),
            ("workspaceterrain", vec!["workspace", "terrain"]),
            ("utfbyte", vec!["utf", "byte"]),
            (
                "maxhealthplayertypemap",
                vec!["max", "health", "player", "type", "map"],
            ),
        ] {
            assert_eq!(
                decode(token),
                Some(expected.into_iter().map(str::to_owned).collect()),
                "`{token}`"
            );
        }
        for token in [
            "faiwtlwexu",
            "bkdfghpmtr",
            "qwertyuiop",
            "controler",
            "numhits",
            "avgpool",
            "strbyte",
            "foffset",
            "xray",
            "theman",
            "goplay",
            "skyhat",
            "baggod",
            "eatpow",
        ] {
            assert!(decode(token).is_none(), "`{token}` must not decode");
        }
    }

    #[test]
    fn unknown_title_case_words_fail_closed_without_splitting() {
        for known in [
            "Highlight",
            "Cooldown",
            "Footstep",
            "Footsteps",
            "Dropdown",
            "Checkpoint",
            "Autocomplete",
            "Properties",
            "Utilities",
            "Settings",
            "Constants",
            "Replica",
            "Acrylic",
            "Quit",
            "Bolt",
            "Knife",
            "Swing",
            "Weld",
            "Joint",
        ] {
            assert_eq!(
                decode(known),
                Some(vec![known.to_owned()]),
                "curated word `{known}` must decode as a single token"
            );
        }
        for token in [
            "Moonlight",
            "Starlight",
            "Sunbeam",
            "Sidewalk",
            "Overtime",
            "Backfire",
            "Bookmark",
        ] {
            assert_eq!(
                decode(token),
                None,
                "unknown TitleCase `{token}` must not be split on lowercase seams"
            );
        }
        assert_eq!(
            decode("maxhealth"),
            Some(vec!["max".to_owned(), "health".to_owned()])
        );
        assert_eq!(
            decode("POWERTYPE"),
            Some(vec!["power".to_owned(), "type".to_owned()])
        );
    }
}
