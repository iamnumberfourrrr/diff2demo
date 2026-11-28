//! Keyboard vocabulary for `Input.dispatchKeyEvent`: the names a plan may use in `press` and the
//! characters `fill` types, mapped to the `key`, `code`, Windows virtual-key code and text Chromium expects.
//!
//! An unknown multi-character name is an error, as in Playwright (`Unknown key`), so a typo in a plan
//! fails loudly instead of silently pressing nothing.

use d2d_types::plan::ClickModifier;
use d2d_types::{Result, err};

/// One key as `Input.dispatchKeyEvent` takes it.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyInfo {
    pub key: String,
    pub code: String,
    pub vk: u32,
    pub text: Option<String>,
}

/// Bit of `modifiers` for a held modifier key: Alt 1, Control 2, Meta 4, Shift 8 (the CDP encoding).
/// Zero for anything that is not a modifier.
pub fn modifier_bit(key: &str) -> u32 {
    match key {
        "Alt" => 1,
        "Control" => 2,
        "Meta" => 4,
        "Shift" => 8,
        _ => 0,
    }
}

/// The key a click modifier holds. `ControlOrMeta` is Meta on macOS and Control elsewhere, Playwright's rule,
/// so a plan written once works on both platforms.
pub fn click_modifier_key(m: ClickModifier) -> &'static str {
    match m {
        ClickModifier::Alt => "Alt",
        ClickModifier::Control => "Control",
        ClickModifier::ControlOrMeta => {
            if cfg!(target_os = "macos") {
                "Meta"
            } else {
                "Control"
            }
        }
        ClickModifier::Meta => "Meta",
        ClickModifier::Shift => "Shift",
    }
}

fn named(name: &str) -> Option<KeyInfo> {
    let (key, code, vk, text): (&str, &str, u32, Option<&str>) = match name {
        "Enter" => ("Enter", "Enter", 13, Some("\r")),
        "Tab" => ("Tab", "Tab", 9, None),
        "Backspace" => ("Backspace", "Backspace", 8, None),
        "Escape" => ("Escape", "Escape", 27, None),
        "Delete" => ("Delete", "Delete", 46, None),
        "Insert" => ("Insert", "Insert", 45, None),
        "Space" => (" ", "Space", 32, Some(" ")),
        "ArrowLeft" => ("ArrowLeft", "ArrowLeft", 37, None),
        "ArrowUp" => ("ArrowUp", "ArrowUp", 38, None),
        "ArrowRight" => ("ArrowRight", "ArrowRight", 39, None),
        "ArrowDown" => ("ArrowDown", "ArrowDown", 40, None),
        "Home" => ("Home", "Home", 36, None),
        "End" => ("End", "End", 35, None),
        "PageUp" => ("PageUp", "PageUp", 33, None),
        "PageDown" => ("PageDown", "PageDown", 34, None),
        "Alt" => ("Alt", "AltLeft", 18, None),
        "Control" => ("Control", "ControlLeft", 17, None),
        "Meta" => ("Meta", "MetaLeft", 91, None),
        "Shift" => ("Shift", "ShiftLeft", 16, None),
        _ => return function_key(name),
    };
    Some(KeyInfo {
        key: key.to_string(),
        code: code.to_string(),
        vk,
        text: text.map(str::to_string),
    })
}

/// `F1`..`F12`: virtual-key codes 112..123.
fn function_key(name: &str) -> Option<KeyInfo> {
    let n: u32 = name.strip_prefix('F')?.parse().ok()?;
    if !(1..=12).contains(&n) {
        return None;
    }
    Some(KeyInfo {
        key: name.to_string(),
        code: name.to_string(),
        vk: 111 + n,
        text: None,
    })
}

/// A single character as typed: letters and digits carry their key code, anything else (punctuation,
/// non-ASCII) goes through as text alone, which is what `Input.insertText`-style typing relies on.
pub fn char_key(c: char) -> KeyInfo {
    let text = Some(c.to_string());
    if c == ' ' {
        return KeyInfo { key: " ".into(), code: "Space".into(), vk: 32, text };
    }
    if c.is_ascii_alphabetic() {
        let upper = c.to_ascii_uppercase();
        return KeyInfo {
            key: c.to_string(),
            code: format!("Key{upper}"),
            vk: upper as u32,
            text,
        };
    }
    if c.is_ascii_digit() {
        return KeyInfo {
            key: c.to_string(),
            code: format!("Digit{c}"),
            vk: c as u32,
            text,
        };
    }
    KeyInfo {
        key: c.to_string(),
        code: String::new(),
        vk: 0,
        text,
    }
}

/// Resolves a plan key name: a named key (`Enter`, `ArrowDown`, `F5`, ...) or a single character.
pub fn key_info(name: &str) -> Result<KeyInfo> {
    if let Some(k) = named(name) {
        return Ok(k);
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Ok(char_key(c)),
        _ => Err(err!("Unknown key: \"{name}\"")),
    }
}

/// The key a click modifier holds, resolved for `Input.dispatchKeyEvent`.
pub fn modifier_info(m: ClickModifier) -> KeyInfo {
    named(click_modifier_key(m)).unwrap_or_else(|| char_key(' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_keys_resolve() {
        assert_eq!(key_info("Enter").map(|k| k.vk).ok(), Some(13));
        assert_eq!(key_info("F12").map(|k| k.vk).ok(), Some(123));
        assert_eq!(key_info("Space").ok().and_then(|k| k.text), Some(" ".into()));
    }

    #[test]
    fn single_characters_resolve() {
        let k = key_info("a").expect("letter");
        assert_eq!((k.code.as_str(), k.vk), ("KeyA", 65));
        let d = key_info("7").expect("digit");
        assert_eq!(d.code, "Digit7");
    }

    #[test]
    fn unknown_names_fail() {
        assert!(key_info("Entr").is_err());
        assert!(key_info("F13").is_err());
    }

    #[test]
    fn modifier_bits() {
        assert_eq!(modifier_bit("Alt") | modifier_bit("Shift"), 9);
        assert_eq!(modifier_bit("a"), 0);
    }
}
