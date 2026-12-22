//! Deterministic text normalization for classification and duplicate detection.
//!
//! Pipeline:
//! 1. Strip common markdown noise (inline links preserve link text and drop URLs;
//!    bare URLs and formatting markers like `` ` ``, `*`, `_`, `#`, `>`, `~` are removed).
//! 2. Lowercase and split into alphanumeric tokens, skipping tokens shorter than 2
//!    characters or composed solely of digits (such as numbered list markers).
//! 3. Drop entries in [`STOPWORDS`].
//! 4. Apply a light, deterministic English suffix-stripping rule via [`stem`] so
//!    common plural and verb forms match (for example `crash`/`crashes`/`crashed`,
//!    `report`/`reports`/`reported`, `save`/`saving`, `normalize`/`normalizing`).
//!
//! No external NLP or stemming crates are used.

use std::collections::BTreeSet;

/// Minimum token length retained after alphanumeric splitting.
pub const MIN_TOKEN_LEN: usize = 2;

/// Small deterministic stopword list removed during normalization.
///
/// Words that commonly carry triage signal (such as `not`, `no`, `slow`, `wrong`,
/// `add`, `fix`, `work`, `error`, `fail`) are intentionally excluded from this list.
pub const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "been", "being", "but", "by", "can", "could", "did",
    "do", "does", "for", "from", "had", "has", "have", "he", "her", "his", "if", "in", "into",
    "is", "it", "its", "just", "me", "my", "of", "on", "or", "our", "out", "she", "should", "so",
    "some", "such", "than", "that", "the", "their", "them", "then", "there", "these", "they",
    "this", "to", "too", "us", "very", "was", "we", "were", "what", "when", "where", "which",
    "while", "who", "will", "with", "would", "you", "your",
];

/// Return `true` if `word` (expected lowercase) is in [`STOPWORDS`].
pub fn is_stopword(word: &str) -> bool {
    STOPWORDS.binary_search(&word).is_ok()
}

/// Strip common markdown noise and bare URLs while keeping readable text.
///
/// - Markdown links `[label](url)` become `label` (dropping the target URL).
/// - Bare `http://` and `https://` URLs are replaced with a space.
/// - Common formatting characters (`` ` ``, `*`, `_`, `~`, `#`, `>`, `|`, `[`, `]`,
///   `(`, `)`) are replaced with spaces so neighboring words do not fuse together.
pub fn strip_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        let rest = &text[idx..];

        // Replace markdown links `[text](url)` with `text`.
        if ch == '[' {
            if let Some((label, after_close)) = parse_markdown_link(rest) {
                out.push(' ');
                out.push_str(label);
                out.push(' ');
                while let Some(&(next_idx, _)) = chars.peek() {
                    if next_idx < idx + after_close {
                        chars.next();
                    } else {
                        break;
                    }
                }
                continue;
            }
        }

        // Skip bare http:// or https:// URLs.
        if (rest.starts_with("http://") || rest.starts_with("https://"))
            && (idx == 0 || !text[..idx].ends_with(|c: char| c.is_alphanumeric()))
        {
            out.push(' ');
            while let Some(&(_, next_ch)) = chars.peek() {
                if next_ch.is_whitespace() || matches!(next_ch, ')' | ']' | '>' | '"' | '\'') {
                    break;
                }
                chars.next();
            }
            continue;
        }

        if matches!(
            ch,
            '`' | '*' | '_' | '~' | '#' | '>' | '|' | '[' | ']' | '(' | ')'
        ) {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }

    out
}

/// If `s` starts with `[label](url)`, return `(label, bytes_consumed)`.
fn parse_markdown_link(s: &str) -> Option<(&str, usize)> {
    let rest = s.strip_prefix('[')?;
    let close_bracket = rest.find(']')?;
    let label = &rest[..close_bracket];
    if label.contains('\n') {
        return None;
    }
    let after_bracket = &rest[close_bracket + 1..];
    let url_rest = after_bracket.strip_prefix('(')?;
    let close_paren = url_rest.find(')')?;
    let url = &url_rest[..close_paren];
    if url.contains('\n') {
        return None;
    }
    // 1 ('[') + close_bracket + 1 (']') + 1 ('(') + close_paren + 1 (')')
    Some((label, 4 + close_bracket + close_paren))
}

/// Split markdown-stripped text into lowercase alphanumeric tokens, excluding
/// tokens shorter than [`MIN_TOKEN_LEN`] or consisting only of digits.
pub fn tokenize_raw(text: &str) -> Vec<String> {
    let cleaned = strip_markdown(text);
    let mut tokens = Vec::new();
    let mut current = String::new();

    for ch in cleaned.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                current.push(lower);
            }
        } else if !current.is_empty() {
            if should_keep_token(&current) {
                tokens.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }

    if should_keep_token(&current) {
        tokens.push(current);
    }

    tokens
}

fn should_keep_token(token: &str) -> bool {
    token.chars().count() >= MIN_TOKEN_LEN && token.chars().any(char::is_alphabetic)
}

/// Apply a light, deterministic English stemming rule to a lowercase token.
///
/// Rules (first matching suffix family applies; minimum lengths avoid mangling
/// short words):
/// - Plurals/3rd-person singular: `-ies` -> `-y`, `-ches`/`-shes`/`-xes`/`-sses`/`-zzes`/`-oes`
///   -> strip `-es`, `-ses` -> strip `-s`, trailing `-s` (not `-ss`, `-us`, `-is`) -> strip `-s`.
/// - Past tense / gerund: `-ied` -> `-y`, `-ing` -> strip `-ing`, `-ed` -> strip `-ed`,
///   followed by double-consonant collapse (`runn` -> `run`, `panick` -> `panic`) and
///   conservative silent-`e` restoration (`sav` -> `save`, `normaliz` -> `normalize`,
///   `tak` -> `take`).
pub fn stem(word: &str) -> String {
    if !word.is_ascii() || word.len() <= 3 {
        return word.to_string();
    }

    let bytes = word.as_bytes();

    // Handle `-ied` -> `-y` (e.g. applied -> apply).
    if let Some(base) = word.strip_suffix("ied") {
        if base.len() >= 2 {
            return format!("{base}y");
        }
    }

    // Handle `-ies` -> `-y` (e.g. repositories -> repository, applies -> apply).
    if let Some(base) = word.strip_suffix("ies") {
        if base.len() >= 2 {
            return format!("{base}y");
        }
    }

    // Handle `-ing` (e.g. crashing -> crash, saving -> save, running -> run).
    if let Some(base) = word.strip_suffix("ing") {
        if base.len() >= 3 && has_vowel(base) {
            return finalize_verbal_stem(base);
        }
    }

    // Handle `-ed` (e.g. crashed -> crash, filtered -> filter, panicked -> panic).
    if let Some(base) = word.strip_suffix("ed") {
        if base.len() >= 3 && has_vowel(base) {
            if base.ends_with('c') && !base.ends_with("ck") {
                return base.to_string();
            }
            return finalize_verbal_stem(base);
        }
    }

    // Handle sibilant/o plurals (crashes -> crash, fixes -> fix, pushes -> push).
    for suffix in ["ches", "shes", "xes", "sses", "zzes", "oes"] {
        if word.len() > suffix.len() + 1 && word.ends_with(suffix) {
            return word[..word.len() - 2].to_string();
        }
    }

    // Handle `-ses` where base ends with silent `e` (cases -> case, parses -> parse).
    if word.len() > 4 && word.ends_with("ses") {
        return word[..word.len() - 1].to_string();
    }

    // Handle regular trailing `-s` (reports -> report, errors -> error, docs -> doc).
    if bytes.ends_with(b"s")
        && !word.ends_with("ss")
        && !word.ends_with("us")
        && !word.ends_with("is")
    {
        return word[..word.len() - 1].to_string();
    }

    word.to_string()
}

fn finalize_verbal_stem(base: &str) -> String {
    // Collapse `-ck` left by `panicking`/`panicked` -> `panic` (leave 4-5 letter roots like `check`/`block`).
    if let Some(stripped) = base.strip_suffix('k') {
        if stripped.ends_with('c') && stripped.len() >= 5 {
            return stripped.to_string();
        }
    }

    // Collapse doubled final consonants (running -> run, stopped -> stop),
    // preserving natural doubles like `ll`, `ss`, `zz`, `ff`.
    let bytes = base.as_bytes();
    if bytes.len() >= 3 {
        let last = bytes[bytes.len() - 1];
        let prev = bytes[bytes.len() - 2];
        if last == prev && !matches!(last, b'l' | b's' | b'z' | b'f') && is_consonant(last) {
            return base[..base.len() - 1].to_string();
        }
    }

    // Restore silent trailing `e` for common English patterns:
    // - 3-letter CVC stems not ending in w/x/y (sav -> save, tak -> take, mak -> make)
    // - verbal suffixes ending in `iz`/`at`/`ut`/`ur`/`iv`/`ov` (normaliz -> normalize)
    // - consonant + `l` (enabl -> enable, handl -> handle)
    if (bytes.len() == 3
        && is_consonant(bytes[0])
        && is_vowel(bytes[1])
        && is_consonant(bytes[2])
        && !matches!(
            bytes[2],
            b'w' | b'x' | b'y' | b'r' | b'n' | b'd' | b't' | b'g'
        ))
        || (bytes.len() >= 4
            && matches!(
                &bytes[bytes.len() - 2..],
                b"iz" | b"at" | b"ut" | b"ur" | b"iv" | b"ov"
            ))
        || (bytes.len() >= 4
            && bytes[bytes.len() - 1] == b'l'
            && is_consonant(bytes[bytes.len() - 2])
            && bytes[bytes.len() - 2] != b'l')
    {
        return format!("{base}e");
    }

    // Handle `tak` -> `take`, `mak` -> `make`, `bak` -> `bake` (ends in `ak` preceded by consonant).
    if bytes.len() == 3 && is_consonant(bytes[0]) && &bytes[1..] == b"ak" {
        return format!("{base}e");
    }

    base.to_string()
}

fn is_vowel(b: u8) -> bool {
    matches!(b, b'a' | b'e' | b'i' | b'o' | b'u' | b'y')
}

fn is_consonant(b: u8) -> bool {
    b.is_ascii_alphabetic() && !is_vowel(b)
}

fn has_vowel(word: &str) -> bool {
    word.bytes().any(is_vowel)
}

/// Normalize text into an ordered list of stemmed, stopword-filtered tokens.
pub fn normalize_tokens(text: &str) -> Vec<String> {
    tokenize_raw(text)
        .into_iter()
        .filter(|tok| !is_stopword(tok))
        .map(|tok| stem(&tok))
        .collect()
}

/// Normalize text into a deterministic sorted set of unique stemmed tokens.
pub fn normalize_token_set(text: &str) -> BTreeSet<String> {
    normalize_tokens(text).into_iter().collect()
}

/// Yield `(byte_start, byte_end, slice)` for each alphanumeric word in `source`.
pub fn word_spans(source: &str) -> Vec<(usize, usize, &str)> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;

    for (idx, ch) in source.char_indices() {
        if ch.is_alphanumeric() {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(s) = start.take() {
            spans.push((s, idx, &source[s..idx]));
        }
    }

    if let Some(s) = start {
        spans.push((s, source.len(), &source[s..]));
    }

    spans
}

/// Find the first word in `source` whose normalized stem equals `target_stem`,
/// returning the exact verbatim slice from `source` (preserving original case).
pub fn find_stemmed_word_span<'a>(source: &'a str, target_stem: &str) -> Option<&'a str> {
    for (_, _, slice) in word_spans(source) {
        let lower = slice.to_lowercase();
        if stem(&lower) == target_stem {
            return Some(slice);
        }
    }
    None
}

/// Find the first case-insensitive word-boundary occurrence of `phrase` in `source`,
/// returning the exact verbatim slice from `source` (preserving original case).
///
/// Matches multi-word phrases even when separated by arbitrary ASCII whitespace.
pub fn find_phrase_span<'a>(source: &'a str, phrase: &str) -> Option<&'a str> {
    let target_words: Vec<String> = phrase
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .collect();
    if target_words.is_empty() {
        return None;
    }

    let source_words = word_spans(source);
    if target_words.len() > source_words.len() {
        return None;
    }

    for window in source_words.windows(target_words.len()) {
        // Ensure words are separated only by whitespace (plus optional apostrophe inside phrases).
        let contiguous = window.windows(2).all(|pair| {
            let between = &source[pair[0].1..pair[1].0];
            !between.is_empty() && between.chars().all(|c| c.is_whitespace())
        });
        if !contiguous {
            continue;
        }
        let matches = window
            .iter()
            .zip(target_words.iter())
            .all(|(sw, tw)| sw.2.to_lowercase() == *tw);
        if matches {
            let start = window[0].0;
            let end = window[window.len() - 1].1;
            return Some(&source[start..end]);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopwords_list_is_sorted_for_binary_search() {
        for pair in STOPWORDS.windows(2) {
            assert!(
                pair[0] < pair[1],
                "STOPWORDS must be strictly sorted: '{}' >= '{}'",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn strip_markdown_keeps_link_text_and_drops_noise() {
        let input = "See [the README](https://example.com/docs) and run `night-shift` **now** https://foo.bar/baz";
        let stripped = strip_markdown(input);
        assert!(stripped.contains("the README"));
        assert!(stripped.contains("night-shift"));
        assert!(stripped.contains("now"));
        assert!(!stripped.contains("https://"));
        assert!(!stripped.contains('`'));
        assert!(!stripped.contains('*'));
    }

    #[test]
    fn stemming_matches_common_inflections() {
        assert_eq!(stem("crash"), "crash");
        assert_eq!(stem("crashes"), "crash");
        assert_eq!(stem("crashed"), "crash");
        assert_eq!(stem("crashing"), "crash");

        assert_eq!(stem("report"), "report");
        assert_eq!(stem("reports"), "report");
        assert_eq!(stem("reported"), "report");
        assert_eq!(stem("reporting"), "report");

        assert_eq!(stem("save"), "save");
        assert_eq!(stem("saves"), "save");
        assert_eq!(stem("saving"), "save");

        assert_eq!(stem("filter"), "filter");
        assert_eq!(stem("filters"), "filter");
        assert_eq!(stem("filtered"), "filter");

        assert_eq!(stem("normalize"), "normalize");
        assert_eq!(stem("normalizing"), "normalize");

        assert_eq!(stem("apply"), "apply");
        assert_eq!(stem("applies"), "apply");
        assert_eq!(stem("applied"), "apply");

        assert_eq!(stem("running"), "run");
        assert_eq!(stem("panicked"), "panic");
        assert_eq!(stem("docs"), "doc");
        assert_eq!(stem("error"), "error");
        assert_eq!(stem("errors"), "error");
        assert_eq!(stem("minutes"), "minute");
        assert_eq!(stem("minute"), "minute");
        assert_eq!(stem("takes"), "take");
        assert_eq!(stem("taking"), "take");
    }

    #[test]
    fn normalize_tokens_removes_stopwords_digits_and_markdown() {
        let tokens = normalize_tokens("1. **Apply** the `Overdue` filter to reports.");
        assert_eq!(tokens, vec!["apply", "overdue", "filter", "report"]);
    }

    #[test]
    fn normalize_token_set_is_sorted_and_deduplicated() {
        let set = normalize_token_set("Crash crashes crashed REPORT reports");
        let list: Vec<&str> = set.iter().map(String::as_str).collect();
        assert_eq!(list, vec!["crash", "report"]);
    }

    #[test]
    fn verbatim_span_helpers_preserve_source_case() {
        let text = "Steps to reproduce: App CRASHES on Overdue filter.";
        assert_eq!(find_stemmed_word_span(text, "crash"), Some("CRASHES"));
        assert_eq!(
            find_phrase_span(text, "steps to reproduce"),
            Some("Steps to reproduce")
        );
        assert_eq!(find_phrase_span(text, "not present"), None);
    }
}
