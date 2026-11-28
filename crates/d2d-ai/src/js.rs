//! JavaScript-compatible text helpers.
//!
//! The planner tools were specified against JavaScript: their output limits count UTF-16 code units and
//! their messages print values with `String(v)`. These keep the same counts and text.

use serde_json::Value;

/// Length in UTF-16 code units, which is what JavaScript's `string.length` counts.
pub(crate) fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The first `n` UTF-16 code units of `s` (JavaScript `slice(0, n)`), never splitting a character.
pub(crate) fn take_utf16(s: &str, n: usize) -> &str {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        units += c.len_utf16();
        if units > n {
            return &s[..i];
        }
    }
    s
}

/// Cut `s` to `max` UTF-16 units and append an ellipsis when it was longer.
pub(crate) fn clip(s: &str, max: usize) -> String {
    if utf16_len(s) > max {
        format!("{}\u{2026}", take_utf16(s, max))
    } else {
        s.to_string()
    }
}

/// `String(v)` for a JSON value, as used when a tool argument is echoed into a log line or message.
pub(crate) fn js_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => js_number(n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".into(),
        Value::Array(items) => items.iter().map(|i| if i.is_null() { String::new() } else { js_string(i) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// JavaScript number-to-string for the values JSON can carry: integers print without a fraction.
pub(crate) fn js_number(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    }
}
