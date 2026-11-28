//! Text to Kokoro token ids, following kokoro-js's `generate` path: normalise the text,
//! phonemise it with espeak-ng, clean up the IPA, then map each symbol to its id in the
//! model's vocabulary. The model takes those ids directly; nothing else happens here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use d2d_types::util::which;
use d2d_types::{err, Result};

use crate::normalize::normalize;

/// Kokoro's `model_max_length` from the tokenizer config. The `$` wrappers count toward it.
const MAX_TOKENS: usize = 512;

/// Id of the `$` symbol that wraps every token sequence (id 0 in the model vocabulary).
const WRAPPER_ID: i64 = 0;

/// Characters kokoro-js keeps verbatim instead of phonemising: the `;:,.!?¡¿—…"«»“”(){}[]`
/// class of its segmenting regex.
const PUNCT: &str = ";:,.!?¡¿—…\"«»“”(){}[]";

/// Characters that may follow a `z` at the end of a word (JS `[;:,.!?¡¿—…"«»“” ]`).
const Z_FOLLOWERS: &str = ";:,.!?¡¿—…\"«»“” ";

/// Path of the system espeak-ng binary. kokoro-js bundles espeak as WASM; this build calls the
/// installed tool instead, because embedding espeak would add megabytes to the binary.
pub(crate) fn espeak_bin() -> Result<PathBuf> {
    which("espeak-ng").ok_or_else(|| {
        err!("espeak-ng is required for Kokoro. Install it (macOS: `brew install espeak-ng`; Debian/Ubuntu: `apt install espeak-ng`) and make sure it is on PATH")
    })
}

/// Reads the character-to-id map from the model's `tokenizer.json` (`model.vocab`). Only
/// single-character keys can be tokens, because the model works on one IPA symbol at a time.
pub(crate) fn load_vocab(path: &Path) -> Result<HashMap<char, i64>> {
    let bytes = std::fs::read(path).map_err(|e| err!("cannot read Kokoro tokenizer {}: {e}", path.display()))?;
    let json: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| err!("Kokoro tokenizer {} is not valid JSON: {e}", path.display()))?;
    let vocab = json
        .get("model")
        .and_then(|m| m.get("vocab"))
        .and_then(|v| v.as_object())
        .ok_or_else(|| err!("Kokoro tokenizer {} has no model.vocab object", path.display()))?;
    let mut out = HashMap::with_capacity(vocab.len());
    for (symbol, id) in vocab {
        let mut chars = symbol.chars();
        if let (Some(ch), None, Some(id)) = (chars.next(), chars.next(), id.as_i64()) {
            out.insert(ch, id);
        }
    }
    Ok(out)
}

/// IPA phonemes for `text` spoken in `voice`. The voice's first letter picks the accent: `a`
/// is US English, anything else is espeak's generic English (as in kokoro-js).
pub(crate) fn to_phonemes(text: &str, voice: &str) -> Result<String> {
    let american = voice.starts_with('a');
    let lang = if american { "en-us" } else { "en" };
    let bin = espeak_bin()?;
    let normalized = normalize(text);
    let mut out = String::with_capacity(normalized.len() * 2);
    for piece in segment(&normalized) {
        match piece {
            Piece::Verbatim(s) => out.push_str(s),
            Piece::Spoken(s) => out.push_str(&espeak_ipa(&bin, s, lang)?),
        }
    }
    Ok(postprocess(&out, american))
}

/// Symbols of the model's vocabulary for `phonemes`, wrapped in `$` and capped at the context
/// window. Symbols outside the vocabulary are dropped: the tokenizer has no unknown-token
/// entry, so this is the only reading that does not invent ids.
pub(crate) fn tokenize(phonemes: &str, vocab: &HashMap<char, i64>) -> Vec<i64> {
    // The two wrappers take two of the window's slots, so at most 510 symbols are kept.
    let symbols = phonemes.chars().filter_map(|c| vocab.get(&c).copied()).take(MAX_TOKENS - 2);
    std::iter::once(WRAPPER_ID).chain(symbols).chain(std::iter::once(WRAPPER_ID)).collect()
}

/// A run of the normalised text: text to phonemise, or punctuation kept as written.
#[derive(Debug, PartialEq)]
enum Piece<'a> {
    Spoken(&'a str),
    Verbatim(&'a str),
}

fn is_separator(ch: char) -> bool {
    ch.is_whitespace() || PUNCT.contains(ch)
}

/// Splits `text` the way kokoro-js does with its regex `(\s*[PUNCT]+\s*)+`. Each maximal run of
/// whitespace and punctuation that holds at least one punctuation mark is kept verbatim; the
/// text between such runs is phonemised. Whitespace with no punctuation stays in the spoken text.
fn segment(text: &str) -> Vec<Piece<'_>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut pieces = Vec::new();
    let mut start = 0; // byte offset of the first char not yet emitted
    let mut k = 0;
    while k < chars.len() {
        let run_start = k;
        let mut has_punct = false;
        while k < chars.len() && is_separator(chars[k].1) {
            has_punct |= PUNCT.contains(chars[k].1);
            k += 1;
        }
        if k == run_start {
            k += 1;
            continue;
        }
        if has_punct {
            let from = chars[run_start].0;
            let to = chars.get(k).map_or(text.len(), |&(b, _)| b);
            if start < from {
                pieces.push(Piece::Spoken(&text[start..from]));
            }
            pieces.push(Piece::Verbatim(&text[from..to]));
            start = to;
        }
    }
    if start < text.len() {
        pieces.push(Piece::Spoken(&text[start..]));
    }
    pieces
}

/// IPA for one piece of text, as kokoro-js's `phonemize` returns it: espeak's output lines
/// (one per input line), empties dropped, joined with spaces. `--` ends option parsing, so
/// text that starts with `-` cannot be read as a flag.
fn espeak_ipa(bin: &Path, text: &str, lang: &str) -> Result<String> {
    let out = Command::new(bin)
        .args(["--ipa", "-q", "-v", lang, "--"])
        .arg(text)
        .output()
        .map_err(|e| err!("cannot run {}: {e}", bin.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(err!("espeak-ng failed on \"{text}\": {}", stderr.trim()));
    }
    let ipa = String::from_utf8_lossy(&out.stdout);
    Ok(ipa.split('\n').filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" "))
}

/// kokoro-js's cleanup of espeak's IPA (its `replace` chain, in the same order). These rules
/// map espeak's symbols to the ones the model was trained on: `r` is written `ɹ`, `x` as `k`,
/// and a few sequences are reordered.
fn postprocess(ipa: &str, american: bool) -> String {
    let s = ipa
        .replace("kəkˈoːɹoʊ", "kˈoʊkəɹoʊ")
        .replace("kəkˈɔːɹəʊ", "kˈəʊkəɹəʊ")
        .replace('ʲ', "j")
        .replace('r', "ɹ")
        .replace('x', "k")
        .replace('ɬ', "l");
    let s = space_before_hundred(&s);
    let s = z_before_end(&s);
    let s = if american { ti_after_nine(&s) } else { s };
    s.trim().to_string()
}

/// `(?<=[a-zɹː])(?=hˈʌndɹɪd)` → " ": "hundred" glued to a preceding sound becomes its own word.
fn space_before_hundred(s: &str) -> String {
    const HUNDRED: &str = "hˈʌndɹɪd";
    let mut out = String::with_capacity(s.len() + 1);
    let mut last = 0;
    for (p, _) in s.match_indices(HUNDRED) {
        let after_sound = s[..p].chars().next_back().is_some_and(|c| c.is_ascii_lowercase() || c == 'ɹ' || c == 'ː');
        if after_sound {
            out.push_str(&s[last..p]);
            out.push(' ');
            last = p;
        }
    }
    out.push_str(&s[last..]);
    out
}

/// ` z(?=[;:,.!?¡¿—…"«»“” ]|$)` → "z": a standalone "z" sound at the end of a word closes up
/// with the word before it.
fn z_before_end(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for (p, _) in s.match_indices(" z") {
        let follows_ok = match s[p + 2..].chars().next() {
            None => true,
            Some(c) => Z_FOLLOWERS.contains(c),
        };
        if follows_ok {
            out.push_str(&s[last..p]);
            out.push('z');
            last = p + 2;
        }
    }
    out.push_str(&s[last..]);
    out
}

/// `(?<=nˈaɪn)ti(?!ː)` → "di", applied only to the US voices (kokoro-js does the same).
fn ti_after_nine(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for (p, _) in s.match_indices("ti") {
        let after_nine = s[..p].ends_with("nˈaɪn");
        let not_long = !s[p + 2..].starts_with('ː');
        if after_nine && not_long {
            out.push_str(&s[last..p]);
            out.push_str("di");
            last = p + 2;
        }
    }
    out.push_str(&s[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small_vocab() -> HashMap<char, i64> {
        [('a', 1), ('b', 2)].into_iter().collect()
    }

    #[test]
    fn tokenize_wraps_and_drops_unknown_symbols() {
        assert_eq!(tokenize("abxb", &small_vocab()), vec![0, 1, 2, 2, 0]);
    }

    #[test]
    fn tokenize_caps_content_at_the_context_window() {
        let ids = tokenize(&"a".repeat(600), &small_vocab());
        assert_eq!(ids.len(), MAX_TOKENS);
        assert_eq!(ids.first(), Some(&0));
        assert_eq!(ids.last(), Some(&0));
    }

    #[test]
    fn load_vocab_keeps_single_char_keys_only() {
        let path = std::env::temp_dir().join(format!("d2d-kokoro-vocab-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"model":{"vocab":{"$":0,"a":1,"ab":2,"b":"x"}}}"#).ok();
        let vocab = load_vocab(&path);
        std::fs::remove_file(&path).ok();
        let vocab = vocab.ok();
        assert_eq!(vocab.as_ref().and_then(|v| v.get(&'$')), Some(&0));
        assert_eq!(vocab.as_ref().and_then(|v| v.get(&'a')), Some(&1));
        assert_eq!(vocab.as_ref().map(|v| v.len()), Some(2));
    }

    #[test]
    fn segment_keeps_punctuation_runs_verbatim() {
        assert_eq!(
            segment("Hello, world!"),
            vec![Piece::Spoken("Hello"), Piece::Verbatim(", "), Piece::Spoken("world"), Piece::Verbatim("!")]
        );
    }

    #[test]
    fn segment_leaves_unpunctuated_whitespace_spoken() {
        assert_eq!(segment("a  b"), vec![Piece::Spoken("a  b")]);
    }

    #[test]
    fn segment_keeps_trailing_separator_run() {
        assert_eq!(segment("a. "), vec![Piece::Spoken("a"), Piece::Verbatim(". ")]);
    }

    #[test]
    fn postprocess_reorders_and_maps_symbols() {
        assert_eq!(postprocess("kəkˈoːɹoʊ", false), "kˈoʊkəɹoʊ");
        assert_eq!(postprocess("rxɬʲ", false), "ɹklj");
    }

    #[test]
    fn postprocess_splits_hundred_after_a_sound() {
        assert_eq!(postprocess("fˈaɪvhˈʌndɹɪd", false), "fˈaɪv hˈʌndɹɪd");
        assert_eq!(postprocess("ðɪshˈʌndɹɪd", false), "ðɪs hˈʌndɹɪd");
    }

    #[test]
    fn postprocess_closes_up_a_final_z() {
        assert_eq!(postprocess("ðeɪ z.", false), "ðeɪz.");
        assert_eq!(postprocess("ðeɪ z", false), "ðeɪz");
        assert_eq!(postprocess("ðeɪ zɪp", false), "ðeɪ zɪp");
    }

    #[test]
    fn postprocess_changes_ti_after_nine_for_us_voices_only() {
        assert_eq!(postprocess("nˈaɪnti", true), "nˈaɪndi");
        assert_eq!(postprocess("nˈaɪnti", false), "nˈaɪnti");
        assert_eq!(postprocess("nˈaɪntiː", true), "nˈaɪntiː");
    }

    /// Expected strings are kokoro-js's espeak output for each piece, with the punctuation
    /// that the segmenter keeps verbatim. Runs only where espeak-ng is installed.
    #[test]
    fn phonemes_match_kokoro_js() {
        if which("espeak-ng").is_none() {
            eprintln!("skipping phonemes_match_kokoro_js: espeak-ng is not on PATH");
            return;
        }
        let cases = [
            ("Hello from the Rust build.", "həlˈoʊ fɹʌmðə ɹˈʌst bˈɪld."),
            ("Hello, world! How are you today? I am fine.", "həlˈoʊ, wˈɜːld! hˌaʊ ɑːɹ juː tədˈeɪ? aɪɐm fˈaɪn."),
            ("Line one\nLine two.", "lˈaɪn wˈʌn lˈaɪn tˈuː."),
            ("  leading and trailing  ", "lˈiːdɪŋ ænd tɹˈeɪlɪŋ"),
            ("It costs 5 dollars", "ɪt kˈɔsts fˈaɪv dˈɑːlɚz"),
            ("hello", "həlˈoʊ"),
            ("The year was 1999 and it cost $3.50 at 9:30.", "ðə jˈɪɹ wʌz nˈaɪntiːn nˈaɪndi nˈaɪn ænd ɪt kˈɔst θɹˈiː dˈɑːlɚz ænd fˈɪfti sˈɛnts æt nˈaɪn θˈɜːɾi."),
            ("Dr. Smith's 3 cats, 12.5% off.", "dˈɑːktɚ smˈɪθz θɹˈiː kˈæts, twˈɛlv pˈɔɪnt fˈaɪv pɚsˈɛnt ˈɔf."),
        ];
        for (text, want) in cases {
            match to_phonemes(text, "af_heart") {
                Ok(got) => assert_eq!(got, want, "phonemes for {text:?}"),
                Err(e) => panic!("to_phonemes({text:?}) failed: {}", e.0),
            }
        }
    }
}
