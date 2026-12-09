//! Import: a Plan from something the author already has (GLOSSARY: Import).
//!
//! - a **Chrome Recorder** export (DevTools → Recorder → Export as JSON),
//! - a **Playwright** test (JavaScript or TypeScript, the first `test(...)` in the file),
//! - a **Cypress** test (the first `it(...)`).
//!
//! No model and no browser: the file is read and its steps are mapped onto Actions. A test checks, a Demo shows, so
//! assertions become waits (`waitUntil visible`, `waitUntil text`) and anything with no Action to map to is listed in
//! `notes` rather than dropped silently. Steps are cut after each Action that changes the page (a click, an Enter, a
//! choice, a drag) and at each `goto`; `test.step('…')` names, where a test has them, become the Narration to start from.
//! The Narration is otherwise empty: *Draft Narration* or the author writes it.

use d2d_types::plan::{Action, Plan, Step};
use d2d_types::{Error, Result};
use serde_json::{Value, json};

/// What an import produced.
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub plan: Plan,
    /// `Chrome Recorder`, `Playwright` or `Cypress`.
    pub source: &'static str,
    /// What could not be carried over, one line each, for the author to read.
    pub notes: Vec<String>,
    /// The origin the file navigates to (`https://app.example`), when it names one: the Target App it was made on.
    pub origin: Option<String>,
}

/// Reads `text` (the file's contents; `name` is only used to say what it is) and maps it onto a Plan. `base_url` is
/// the Target App's URL from the config, when there is one: addresses on its origin become paths.
pub fn import(name: &str, text: &str, base_url: Option<&str>) -> Result<Imported> {
    let trimmed = text.trim_start();
    let mut out = if trimmed.starts_with('{') {
        let v: Value = serde_json::from_str(text).map_err(|e| Error(format!("{name} is not valid JSON: {e}")))?;
        if !v.get("steps").is_some_and(Value::is_array) {
            return Err(Error(format!("{name} has no \"steps\": export the recording from Chrome's Recorder panel as JSON")));
        }
        recorder(&v)
    } else if has_call(text, "cy") {
        script(text, Dialect::Cypress)
    } else if has_call(text, "page") {
        script(text, Dialect::Playwright)
    } else {
        return Err(Error(format!(
            "{name} is not something diff2demo can import: it takes a Chrome Recorder JSON export, a Playwright test or a Cypress test"
        )));
    };
    let (plan, origin) = finish(std::mem::take(&mut out.title), std::mem::take(&mut out.items), base_url);
    if plan.steps.is_empty() {
        return Err(Error(format!("{name} has nothing to show: no navigation, click or typing was found in it")));
    }
    Ok(Imported { plan, source: out.source, notes: out.notes, origin })
}

fn has_call(text: &str, object: &str) -> bool {
    text.match_indices(object).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + object.len()..].chars().next();
        after == Some('.') && !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '$')
    })
}

/// One thing read from the file, in order.
enum Item {
    Do(Action),
    /// A Step begins here; with a name when the file gave one.
    Cut(Option<String>),
    /// A named Step's block ended: what follows is cut by the usual rule again.
    End,
}

struct Draft {
    title: String,
    source: &'static str,
    items: Vec<Item>,
    notes: Vec<String>,
}

fn action(v: Value) -> Action {
    // Every literal below is a valid Action; a mistake here is a bug the tests catch.
    serde_json::from_value(v).unwrap_or(Action::Wait { seconds: Some(0.0), until: None, cut: None })
}

fn origin_of(url: &str) -> Option<&str> {
    let after = url.find("://")? + 3;
    let end = url[after..].find(['/', '?', '#']).map_or(url.len(), |e| after + e);
    Some(&url[..end])
}

/// `url` as a `goto` path: a path on the Target App's origin, the whole URL elsewhere.
fn to_path(url: &str, origin: Option<&str>) -> String {
    match (origin_of(url), origin) {
        (Some(o), Some(base)) if o.eq_ignore_ascii_case(base) => {
            let rest = &url[o.len()..];
            if rest.is_empty() { "/".into() } else { rest.into() }
        }
        _ => url.to_string(),
    }
}

/// Whether an Action changes the page, so that what follows reads as the next Step.
fn commits(a: &Action) -> bool {
    match a {
        Action::Click { .. } | Action::Select { .. } | Action::Drag { .. } => true,
        Action::Press { key, .. } => key.ends_with("Enter"),
        _ => false,
    }
}

/// Items into a Plan: the first address is the start path, Steps are cut at marks, at each later `goto`, and after
/// each Action that changes the page (waits that follow it stay with it).
fn finish(title: String, items: Vec<Item>, base_url: Option<&str>) -> (Plan, Option<String>) {
    let first_url = items.iter().find_map(|i| match i {
        Item::Do(Action::Goto { path }) => Some(path.clone()),
        _ => None,
    });
    let file_origin = first_url.as_deref().and_then(origin_of).map(str::to_owned);
    // Addresses are made relative to the config's Target App, or to the file's own first address without one.
    let origin = base_url.and_then(origin_of).map(str::to_owned).or_else(|| file_origin.clone());
    let mut named = false;
    let mut plan = Plan::new(if title.is_empty() { "Imported Demo".to_string() } else { title }, "/");
    let mut steps: Vec<Step> = Vec::new();
    let mut open = false;
    let mut committed = false;
    let mut started = false;
    for item in items {
        match item {
            Item::Cut(name) => {
                named = name.is_some();
                steps.push(Step { narration: name.unwrap_or_default(), actions: Vec::new() });
                open = true;
                committed = false;
            }
            Item::End => {
                named = false;
                open = false;
                committed = false;
            }
            Item::Do(a) => {
                let a = match a {
                    Action::Goto { path } => {
                        let path = to_path(&path, origin.as_deref());
                        if !started && steps.iter().all(|s| s.actions.is_empty()) {
                            started = true;
                            plan.start_path = path;
                            continue;
                        }
                        Action::Goto { path }
                    }
                    other => other,
                };
                started = true;
                let is_wait = matches!(a, Action::Wait { .. } | Action::WaitUntil { .. });
                // A named step is cut only where the file says so.
                let cut = !named && (matches!(a, Action::Goto { .. }) || (committed && !is_wait));
                if !open || cut {
                    steps.push(Step { narration: String::new(), actions: Vec::new() });
                    open = true;
                    committed = false;
                }
                committed = committed || commits(&a);
                if let Some(s) = steps.last_mut() {
                    s.actions.push(a);
                }
            }
        }
    }
    plan.steps = steps.into_iter().filter(|s| !s.actions.is_empty() || !s.narration.is_empty()).collect();
    (plan, file_origin)
}

// ---------------------------------------------------------------------------------------------------------------
// Chrome Recorder
// ---------------------------------------------------------------------------------------------------------------

/// One selector of a Recorder step, as ours. A step lists alternatives, each a chain (more than one entry pierces a
/// shadow root, which a selector here cannot); the plain CSS one is the most stable, then text, ARIA and XPath.
fn recorder_selector(step: &Value) -> Option<String> {
    let chains: Vec<&str> = step
        .get("selectors")?
        .as_array()?
        .iter()
        .filter_map(|c| match c {
            Value::String(s) => Some(s.as_str()),
            Value::Array(parts) if parts.len() == 1 => parts[0].as_str(),
            _ => None,
        })
        .collect();
    let prefixed = |p: &str| chains.iter().find_map(|c| c.strip_prefix(p));
    let css = chains.iter().find(|c| !["aria/", "xpath/", "pierce/", "text/"].iter().any(|p| c.starts_with(p))).copied();
    let aria_role = prefixed("aria/").and_then(|a| {
        // `aria/Save[role="button"]`
        let (name, rest) = a.split_once("[role=\"")?;
        let role = rest.strip_suffix("\"]")?;
        Some(format!("role={role}[name={}]", Value::String(name.to_string())))
    });
    let sel = css
        .map(str::to_owned)
        .or_else(|| prefixed("pierce/").map(str::to_owned))
        .or(aria_role)
        .or_else(|| prefixed("text/").map(|t| format!("text={}", Value::String(t.to_string()))))
        .or_else(|| prefixed("xpath/").map(str::to_owned))?;
    // `frame: [0, 1]` walks iframes by position.
    let frames: String = step
        .get("frame")
        .and_then(Value::as_array)
        .map(|f| f.iter().filter_map(Value::as_u64).map(|i| format!("iframe >> nth={i} >>> ")).collect())
        .unwrap_or_default();
    Some(format!("{frames}{sel}"))
}

fn recorder(v: &Value) -> Draft {
    let mut d = Draft {
        title: v.get("title").and_then(Value::as_str).unwrap_or_default().trim().to_string(),
        source: "Chrome Recorder export",
        items: Vec::new(),
        notes: Vec::new(),
    };
    let mut held: Vec<&str> = Vec::new();
    let mut scroll_y = 0.0;
    let steps = v.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
    for (i, s) in steps.iter().enumerate() {
        let n = i + 1;
        let kind = s.get("type").and_then(Value::as_str).unwrap_or_default();
        let sel = recorder_selector(s);
        let need = |d: &mut Draft| -> Option<String> {
            if sel.is_none() {
                d.notes.push(format!("step {n} ({kind}): no selector diff2demo can use (it reaches into a shadow root); left out"));
            }
            sel.clone()
        };
        match kind {
            "navigate" => {
                if let Some(url) = s.get("url").and_then(Value::as_str) {
                    d.items.push(Item::Do(Action::Goto { path: url.to_string() }));
                    scroll_y = 0.0;
                }
            }
            "click" | "doubleClick" => {
                if let Some(selector) = need(&mut d) {
                    let mut a = json!({"action": "click", "selector": selector});
                    if kind == "doubleClick" {
                        a["double"] = json!(true);
                    }
                    let mods: Vec<&str> = held.iter().filter(|m| **m != "Shift" || held.len() > 1).copied().collect();
                    if !held.is_empty() {
                        a["modifiers"] = json!(if mods.is_empty() { held.clone() } else { mods });
                    }
                    d.items.push(Item::Do(action(a)));
                }
            }
            "change" => {
                if let Some(selector) = need(&mut d) {
                    let value = s.get("value").and_then(Value::as_str).unwrap_or_default();
                    // The export does not say what kind of field changed; a selector that names a <select> does.
                    let tail = selector.rsplit([' ', '>']).next().unwrap_or(&selector).to_ascii_lowercase();
                    let verb = if tail.starts_with("select") { "select" } else { "fill" };
                    d.items.push(Item::Do(action(json!({"action": verb, "selector": selector, "value": value}))));
                }
            }
            "hover" => {
                if let Some(selector) = need(&mut d) {
                    d.items.push(Item::Do(action(json!({"action": "hover", "selector": selector}))));
                }
            }
            "keyDown" => {
                let key = s.get("key").and_then(Value::as_str).unwrap_or_default();
                match key {
                    "Control" | "Alt" | "Meta" | "Shift" => {
                        if !held.contains(&key) {
                            held.push(match key {
                                "Control" => "Control",
                                "Alt" => "Alt",
                                "Meta" => "Meta",
                                _ => "Shift",
                            });
                        }
                    }
                    _ => {
                        let chord = held.iter().any(|m| *m != "Shift");
                        if ["Enter", "Escape", "Tab"].contains(&key) || chord {
                            let combo = held.iter().copied().chain([key]).collect::<Vec<_>>().join("+");
                            d.items.push(Item::Do(action(json!({"action": "press", "key": combo}))));
                        }
                    }
                }
            }
            "keyUp" => {
                let key = s.get("key").and_then(Value::as_str).unwrap_or_default();
                held.retain(|m| *m != key);
            }
            "scroll" => {
                if let Some(selector) = sel.clone() {
                    d.items.push(Item::Do(action(json!({"action": "scroll", "selector": selector}))));
                } else {
                    let y = s.get("y").and_then(Value::as_f64).unwrap_or(0.0);
                    let by = (y - scroll_y).round();
                    scroll_y = y;
                    if by != 0.0 {
                        d.items.push(Item::Do(action(json!({"action": "scroll", "by": by}))));
                    }
                }
            }
            "waitForElement" => {
                if let Some(selector) = need(&mut d) {
                    let until = if s.get("visible").and_then(Value::as_bool) == Some(false) { "hidden" } else { "visible" };
                    d.items.push(Item::Do(action(json!({"action": "waitUntil", "until": until, "value": selector}))));
                }
            }
            "setViewport" | "emulateNetworkConditions" | "close" => {}
            "waitForExpression" => d.notes.push(format!("step {n}: a wait for a JavaScript expression has no Action; left out")),
            other => d.notes.push(format!("step {n}: \"{other}\" has no Action; left out")),
        }
    }
    d
}

// ---------------------------------------------------------------------------------------------------------------
// Playwright and Cypress: a small reader of call chains, not a JavaScript parser
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Dialect {
    Playwright,
    Cypress,
}

/// One argument of a call, as far as an import needs to tell them apart.
#[derive(Debug, Clone, PartialEq)]
enum Arg {
    Str(String),
    Num(f64),
    /// `/save/i`: its source.
    Regex(String),
    /// `{ name: 'Save', exact: true }`, keys and raw values.
    Object(Vec<(String, Arg)>),
    /// Anything else, kept as written (a nested locator, a variable).
    Raw(String),
}

impl Arg {
    fn text(&self) -> Option<&str> {
        match self {
            Arg::Str(s) | Arg::Regex(s) => Some(s),
            _ => None,
        }
    }
    fn field(&self, key: &str) -> Option<&Arg> {
        match self {
            Arg::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

/// One link of a chain: `getByRole('button', { name: 'Save' })` or a bare property (`keyboard`).
#[derive(Debug, Clone, PartialEq)]
struct Call {
    name: String,
    args: Option<Vec<Arg>>,
}

/// The end of a string literal that starts at `start` (its opening quote), honouring backslashes.
fn string_end(b: &[u8], start: usize) -> usize {
    let q = b[start];
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            c if c == q => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

/// The index just past the bracket that closes the one at `open`.
fn close_of(b: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'\'' | b'"' | b'`' => {
                i = string_end(b, i);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn split_top(s: &str, sep: u8) -> Vec<&str> {
    let b = s.as_bytes();
    let mut parts = Vec::new();
    let (mut i, mut from) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'\'' | b'"' | b'`' => {
                i = string_end(b, i);
                continue;
            }
            b'(' | b'[' | b'{' => {
                i = close_of(b, i);
                continue;
            }
            c if c == sep => {
                parts.push(&s[from..i]);
                from = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&s[from.min(s.len())..]);
    parts
}

fn parse_arg(raw: &str) -> Arg {
    let t = raw.trim();
    let b = t.as_bytes();
    match b.first() {
        Some(b'\'' | b'"' | b'`') if string_end(b, 0) == b.len() && b.len() >= 2 => Arg::Str(unescape(&t[1..t.len() - 1])),
        Some(b'/') if t.len() > 2 && t[1..].contains('/') => {
            let end = t.rfind('/').unwrap_or(t.len());
            Arg::Regex(unescape(&t[1..end]).trim_start_matches('^').trim_end_matches('$').to_string())
        }
        Some(b'{') if close_of(b, 0) == b.len() => Arg::Object(
            split_top(&t[1..t.len() - 1], b',')
                .into_iter()
                .filter_map(|pair| {
                    let (k, v) = pair.split_once(':')?;
                    Some((k.trim().trim_matches(['\'', '"']).to_string(), parse_arg(v)))
                })
                .collect(),
        ),
        _ => match t.parse::<f64>() {
            Ok(n) => Arg::Num(n),
            Err(_) => Arg::Raw(t.to_string()),
        },
    }
}

/// `page.getByRole('button', { name: 'Save' }).click()` → its links. `None` when `s` is not a chain of calls.
fn parse_chain(s: &str) -> Option<Vec<Call>> {
    let b = s.as_bytes();
    let mut calls = Vec::new();
    let mut i = 0;
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
            i += 1;
        }
        if i == start {
            return None;
        }
        let name = s[start..i].to_string();
        let args = if i < b.len() && b[i] == b'(' {
            let end = close_of(b, i);
            let inner = &s[i + 1..end.saturating_sub(1).max(i + 1)];
            i = end;
            Some(if inner.trim().is_empty() { Vec::new() } else { split_top(inner, b',').into_iter().map(parse_arg).collect() })
        } else {
            None
        };
        calls.push(Call { name, args });
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            continue;
        }
        break;
    }
    Some(calls)
}

/// The file as logical statements: comments dropped, a line that starts with `.` joined to the one before.
fn statements(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut depth_open = false;
    for line in text.lines() {
        let line = strip_comment(line);
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let continues = t.starts_with('.') || depth_open;
        match out.last_mut() {
            Some(prev) if continues => {
                prev.push(' ');
                prev.push_str(t);
            }
            _ => out.push(t.to_string()),
        }
        // A call whose arguments run over several lines is one statement.
        depth_open = out.last().is_some_and(|s| unbalanced(s));
    }
    out
}

fn strip_comment(line: &str) -> &str {
    let b = line.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        match b[i] {
            b'\'' | b'"' | b'`' => {
                i = string_end(b, i);
                continue;
            }
            b'/' if b[i + 1] == b'/' && (i == 0 || b[i - 1] != b':') => return &line[..i],
            _ => {}
        }
        i += 1;
    }
    line
}

/// Whether a statement still has an open `(` that is an argument list (not the `{` of a callback body).
fn unbalanced(s: &str) -> bool {
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\'' | b'"' | b'`' => {
                i = string_end(b, i);
                continue;
            }
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            // The body of a callback: what is inside it are statements of their own.
            b'{' if s[..i].trim_end().ends_with("=>") || s[..i].trim_end().ends_with(')') => return false,
            _ => {}
        }
        i += 1;
    }
    depth > 0
}

fn quoted(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

/// Accumulates a selector from locator links.
#[derive(Default, Clone)]
struct Locator {
    frames: String,
    parts: Vec<String>,
}

impl Locator {
    fn selector(&self) -> Option<String> {
        (!self.parts.is_empty()).then(|| format!("{}{}", self.frames, self.parts.join(" >> ")))
    }
}

fn label_xpath(label: &str) -> Option<String> {
    if label.contains('"') {
        return None;
    }
    Some(format!(
        "//*[@aria-label=\"{label}\" or @id=//label[contains(normalize-space(.),\"{label}\")]/@for] | //label[contains(normalize-space(.),\"{label}\")]//*[self::input or self::textarea or self::select]"
    ))
}

/// Applies one locator link. Returns false when the link is not a locator (it is the action).
fn locate(loc: &mut Locator, c: &Call, notes: &mut Vec<String>) -> bool {
    let args = c.args.as_deref().unwrap_or(&[]);
    let first = args.first().and_then(Arg::text);
    let exact = args.get(1).and_then(|o| o.field("exact")).is_some_and(|v| *v == Arg::Raw("true".into()));
    match (c.name.as_str(), first) {
        ("locator" | "get" | "find" | "$", Some(s)) => loc.parts.push(s.to_string()),
        ("frameLocator", Some(s)) => {
            loc.frames.push_str(&format!("{}{s} >>> ", loc.parts.join(" >> ")));
            loc.parts.clear();
        }
        ("getByRole" | "findByRole", Some(role)) => {
            let name = args.get(1).and_then(|o| o.field("name")).and_then(Arg::text);
            loc.parts.push(match name {
                Some(n) => format!("role={role}[name={}]", quoted(n)),
                None => format!("role={role}"),
            });
        }
        ("getByText" | "findByText", Some(t)) => loc.parts.push(if exact { format!("text={}", quoted(t)) } else { format!("text={t}") }),
        ("getByLabel" | "findByLabelText", Some(l)) => match label_xpath(l) {
            Some(x) => loc.parts.push(x),
            None => notes.push(format!("a label with a quote in it ({l}) cannot be a selector; pick that element in the Studio")),
        },
        ("getByPlaceholder" | "findByPlaceholderText", Some(p)) => loc.parts.push(format!("[placeholder*={} i]", quoted(p))),
        ("getByTestId" | "findByTestId", Some(id)) => loc.parts.push(format!("[data-testid={}]", quoted(id))),
        ("getByTitle" | "findByTitle", Some(t)) => loc.parts.push(format!("[title*={} i]", quoted(t))),
        ("getByAltText" | "findByAltText", Some(t)) => loc.parts.push(format!("[alt*={} i]", quoted(t))),
        ("contains", Some(t)) => match args.get(1).and_then(Arg::text) {
            // cy.contains('button', 'Save')
            Some(text) => loc.parts.push(format!("{t}:has-text({})", quoted(text))),
            None => loc.parts.push(format!("text={t}")),
        },
        ("first", _) => loc.parts.push("nth=0".into()),
        ("last", _) => loc.parts.push("nth=-1".into()),
        ("nth" | "eq", _) => match args.first() {
            Some(Arg::Num(n)) => loc.parts.push(format!("nth={}", *n as i64)),
            _ => return false,
        },
        ("filter", _) => match args.first().and_then(|o| o.field("hasText")).and_then(Arg::text) {
            Some(t) if loc.parts.last().is_some_and(|p| !p.contains('=') || p.starts_with('[')) => {
                if let Some(last) = loc.parts.last_mut() {
                    last.push_str(&format!(":has-text({})", quoted(t)));
                }
            }
            _ => notes.push("a .filter(…) could not be carried over; its selector may match more than one element".into()),
        },
        _ => return false,
    }
    true
}

fn seconds(ms: Option<&Arg>) -> f64 {
    match ms {
        Some(Arg::Num(n)) => (n / 100.0).round() / 10.0,
        _ => 1.0,
    }
}

/// A URL pattern (`**/tasks`, `/tasks/`) as the part of the URL a `waitUntil url` looks for.
fn url_part(a: Option<&Arg>) -> Option<String> {
    let s = a?.text()?.replace("**", "").replace('*', "");
    let s = s.trim_matches('\\').to_string();
    (!s.is_empty()).then_some(s)
}

/// The Actions of an action link on `loc` (Playwright and Cypress share most names).
fn act(dialect: Dialect, loc: &Locator, c: &Call, d: &mut Draft, line: &str) {
    let args = c.args.as_deref().unwrap_or(&[]);
    let text = args.first().and_then(Arg::text);
    let Some(selector) = loc.selector() else {
        d.notes.push(format!("no element named in: {}", short(line)));
        return;
    };
    let mut push = |v: Value| d.items.push(Item::Do(action(v)));
    match c.name.as_str() {
        "click" | "check" | "uncheck" | "tap" | "setChecked" => push(json!({"action": "click", "selector": selector})),
        "dblclick" => push(json!({"action": "click", "selector": selector, "double": true})),
        "fill" | "pressSequentially" => push(json!({"action": "fill", "selector": selector, "value": text.unwrap_or_default()})),
        "clear" => push(json!({"action": "fill", "selector": selector, "value": ""})),
        "type" => {
            let raw = text.unwrap_or_default();
            if dialect == Dialect::Cypress {
                // cy.type('milk{enter}'): the text, then the keys in braces.
                let (value, keys) = cypress_keys(raw);
                if !value.is_empty() {
                    push(json!({"action": "fill", "selector": selector, "value": value}));
                }
                for k in keys {
                    push(json!({"action": "press", "key": k, "selector": selector}));
                }
            } else {
                push(json!({"action": "fill", "selector": selector, "value": raw}));
            }
        }
        "press" => push(json!({"action": "press", "key": text.unwrap_or("Enter"), "selector": selector})),
        "hover" => push(json!({"action": "hover", "selector": selector})),
        "trigger" if matches!(text, Some("mouseover" | "mouseenter")) => push(json!({"action": "hover", "selector": selector})),
        "selectOption" | "select" => {
            let value = text.map(str::to_owned).or_else(|| {
                let o = args.first()?;
                o.field("label").or_else(|| o.field("value")).and_then(Arg::text).map(str::to_owned)
            });
            match value {
                Some(v) => push(json!({"action": "select", "selector": selector, "value": v})),
                None => d.notes.push(format!("a dropdown choice that is not plain text was left out: {}", short(line))),
            }
        }
        "scrollIntoViewIfNeeded" | "scrollIntoView" => push(json!({"action": "scroll", "selector": selector})),
        "dragTo" => {
            let to = match args.first() {
                Some(Arg::Raw(raw)) => parse_chain(raw).and_then(|calls| {
                    let mut l = Locator::default();
                    for c in calls.iter().skip(1) {
                        locate(&mut l, c, &mut d.notes);
                    }
                    l.selector()
                }),
                _ => None,
            };
            match to {
                Some(to) => d.items.push(Item::Do(action(json!({"action": "drag", "selector": selector, "to": to})))),
                None => d.notes.push(format!("a drag whose target is not written in place was left out: {}", short(line))),
            }
        }
        "waitFor" => {
            let hidden = args.first().and_then(|o| o.field("state")).and_then(Arg::text).is_some_and(|s| s == "hidden" || s == "detached");
            push(json!({"action": "waitUntil", "until": if hidden { "hidden" } else { "visible" }, "value": selector}));
        }
        "should" => should(&selector, args, d),
        "focus" | "blur" | "then" | "as" | "within" | "invoke" | "its" | "each" | "screenshot" | "highlight" => {}
        "setInputFiles" | "selectFile" | "attachFile" => d.notes.push(format!("a file upload cannot be shown from an import: {}", short(line))),
        other => d.notes.push(format!(".{other}(…) has no Action; left out: {}", short(line))),
    }
}

/// `milk{enter}` → (`milk`, [`Enter`]).
fn cypress_keys(raw: &str) -> (String, Vec<String>) {
    let mut value = String::new();
    let mut keys = Vec::new();
    let mut rest = raw;
    while let Some(open) = rest.find('{') {
        value.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}') else { break };
        match rest[open + 1..open + close].to_ascii_lowercase().as_str() {
            "enter" => keys.push("Enter".to_string()),
            "esc" => keys.push("Escape".to_string()),
            "tab" => keys.push("Tab".to_string()),
            _ => {}
        }
        rest = &rest[open + close + 1..];
    }
    value.push_str(rest);
    (value, keys)
}

/// A Cypress `.should(…)` on an element: the ones that wait for something to show become waits.
fn should(selector: &str, args: &[Arg], d: &mut Draft) {
    let chainer = args.first().and_then(Arg::text).unwrap_or_default();
    let value = args.get(1).and_then(Arg::text);
    match (chainer, value) {
        ("be.visible" | "exist", _) => d.items.push(Item::Do(action(json!({"action": "waitUntil", "until": "visible", "value": selector})))),
        ("not.exist" | "not.be.visible", _) => d.items.push(Item::Do(action(json!({"action": "waitUntil", "until": "hidden", "value": selector})))),
        ("contain" | "contain.text" | "have.text" | "include.text", Some(t)) => {
            d.items.push(Item::Do(action(json!({"action": "waitUntil", "until": "text", "value": t}))));
        }
        _ => {}
    }
}

fn short(line: &str) -> String {
    let t = line.trim();
    if t.chars().count() > 90 { format!("{}…", t.chars().take(89).collect::<String>()) } else { t.to_string() }
}

/// `expect(locator).toBeVisible()` and friends: the checks that wait for something to show become waits.
fn expectation(calls: &[Call], d: &mut Draft) {
    let Some(subject) = calls.first().and_then(|c| c.args.as_ref()).and_then(|a| a.first()) else { return };
    let Arg::Raw(raw) = subject else { return };
    let negated = calls.iter().any(|c| c.name == "not");
    let Some(matcher) = calls.last() else { return };
    let margs = matcher.args.as_deref().unwrap_or(&[]);
    let on_page = raw.trim() == "page";
    let selector = parse_chain(raw).and_then(|chain| {
        let mut l = Locator::default();
        for c in chain.iter().skip(1) {
            locate(&mut l, c, &mut d.notes);
        }
        l.selector()
    });
    let wait = |until: &str, value: String| Item::Do(action(json!({"action": "waitUntil", "until": until, "value": value})));
    match (matcher.name.as_str(), selector, on_page) {
        ("toHaveURL", _, true) => {
            if let Some(part) = url_part(margs.first()) {
                d.items.push(wait("url", part));
            }
        }
        ("toBeVisible" | "toBeAttached" | "toBeEnabled" | "toBeInViewport", Some(sel), _) => d.items.push(wait(if negated { "hidden" } else { "visible" }, sel)),
        ("toBeHidden", Some(sel), _) => d.items.push(wait(if negated { "visible" } else { "hidden" }, sel)),
        ("toHaveText" | "toContainText", Some(_), _) if !negated => {
            if let Some(t) = margs.first().and_then(Arg::text) {
                d.items.push(wait("text", t.to_string()));
            }
        }
        // Any other check says what must be true, not what to show.
        _ => {}
    }
}

fn script(text: &str, dialect: Dialect) -> Draft {
    let mut d = Draft {
        title: String::new(),
        source: if dialect == Dialect::Playwright { "Playwright test" } else { "Cypress test" },
        items: Vec::new(),
        notes: Vec::new(),
    };
    let mut tests = 0;
    // Block depth, counted from statements that open (`… {`) and close (`}…`) a block, to know where a
    // `test.step` ends.
    let mut depth = 0i32;
    let mut step_depth: Option<i32> = None;
    for line in statements(text) {
        let whole = line.trim();
        if whole.starts_with('}') {
            depth -= 1;
            if step_depth == Some(depth) {
                step_depth = None;
                d.items.push(Item::End);
            }
        }
        let at = depth;
        if whole.ends_with('{') {
            depth += 1;
        }
        let mut s = whole.trim_end_matches(';').trim();
        for prefix in ["await ", "return ", "void "] {
            s = s.strip_prefix(prefix).unwrap_or(s).trim_start();
        }
        // `const x = await page…`
        if ["const ", "let ", "var "].iter().any(|k| s.starts_with(k))
            && let Some((_, rhs)) = s.split_once('=')
        {
            s = rhs.trim().strip_prefix("await ").unwrap_or(rhs.trim());
        }
        let head: String = s.chars().take_while(|c| c.is_alphanumeric() || *c == '.' || *c == '_').collect();
        match head.as_str() {
            "test" | "it" | "test.only" | "it.only" | "specify" => {
                tests += 1;
                if tests == 1 {
                    d.title = first_string(s).unwrap_or_default();
                } else if tests == 2 {
                    d.notes.push("the file has more than one test; only the first was imported".into());
                }
                continue;
            }
            "test.step" => {
                if tests <= 1 {
                    d.items.push(Item::Cut(first_string(s)));
                    step_depth = Some(at);
                }
                continue;
            }
            _ => {}
        }
        if tests > 1 {
            continue;
        }
        let Some(calls) = parse_chain(s) else { continue };
        let Some(root) = calls.first() else { continue };
        match (root.name.as_str(), dialect) {
            ("expect", Dialect::Playwright) => expectation(&calls, &mut d),
            ("page", Dialect::Playwright) => playwright_page(&calls[1..], &mut d, &line),
            ("cy", Dialect::Cypress) => cypress(&calls[1..], &mut d, &line),
            _ => {}
        }
    }
    d
}

/// The first string literal in `s`: the name of a `test('…')` or a `test.step('…')`.
fn first_string(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let start = b.iter().position(|c| matches!(c, b'\'' | b'"' | b'`'))?;
    let end = string_end(b, start);
    (end > start + 1).then(|| unescape(&s[start + 1..end - 1]))
}

fn playwright_page(calls: &[Call], d: &mut Draft, line: &str) {
    let Some(first) = calls.first() else { return };
    let args = first.args.as_deref().unwrap_or(&[]);
    let text = args.first().and_then(Arg::text);
    let push = |d: &mut Draft, v: Value| d.items.push(Item::Do(action(v)));
    match first.name.as_str() {
        "goto" => {
            if let Some(url) = text {
                push(d, json!({"action": "goto", "path": url}));
            }
        }
        "waitForTimeout" => push(d, json!({"action": "wait", "seconds": seconds(args.first())})),
        "waitForURL" => {
            if let Some(part) = url_part(args.first()) {
                push(d, json!({"action": "waitUntil", "until": "url", "value": part}));
            }
        }
        "waitForLoadState" if text == Some("networkidle") => push(d, json!({"action": "waitUntil", "until": "network-idle"})),
        "waitForLoadState" | "bringToFront" | "setViewportSize" | "pause" | "close" | "screenshot" | "on" | "route" | "evaluate" | "addInitScript" => {}
        "waitForSelector" => {
            if let Some(sel) = text {
                push(d, json!({"action": "waitUntil", "until": "visible", "value": sel}));
            }
        }
        "keyboard" => match calls.get(1) {
            Some(k) if k.name == "press" => {
                let key = k.args.as_ref().and_then(|a| a.first()).and_then(Arg::text).unwrap_or("Enter");
                push(d, json!({"action": "press", "key": key}));
            }
            _ => d.notes.push(format!("typing with page.keyboard has no field to fill; left out: {}", short(line))),
        },
        "mouse" => d.notes.push(format!("a raw mouse move has no element; left out: {}", short(line))),
        "reload" | "goBack" | "goForward" => d.notes.push(format!("page.{}() has no Action; left out", first.name)),
        // The older page.click('sel') forms: the selector is the first argument, the rest are the action's.
        "click" | "dblclick" | "fill" | "type" | "press" | "hover" | "check" | "uncheck" | "selectOption" | "tap" | "setInputFiles" => {
            let Some(sel) = text else { return };
            let loc = Locator { frames: String::new(), parts: vec![sel.to_string()] };
            let rest = Call { name: first.name.clone(), args: Some(args.iter().skip(1).cloned().collect()) };
            act(Dialect::Playwright, &loc, &rest, d, line);
        }
        _ => {
            let mut loc = Locator::default();
            let mut acted = false;
            for c in calls {
                if locate(&mut loc, c, &mut d.notes) {
                    continue;
                }
                act(Dialect::Playwright, &loc, c, d, line);
                acted = true;
                break;
            }
            let _ = acted;
        }
    }
}

fn cypress(calls: &[Call], d: &mut Draft, line: &str) {
    let Some(first) = calls.first() else { return };
    let args = first.args.as_deref().unwrap_or(&[]);
    let text = args.first().and_then(Arg::text);
    match first.name.as_str() {
        "visit" => {
            if let Some(url) = text {
                d.items.push(Item::Do(action(json!({"action": "goto", "path": url}))));
            }
        }
        "wait" => {
            if let Some(Arg::Num(_)) = args.first() {
                d.items.push(Item::Do(action(json!({"action": "wait", "seconds": seconds(args.first())}))));
            }
        }
        "url" | "location" => {
            // cy.url().should('include', '/tasks')
            if let Some(s) = calls.get(1).filter(|c| c.name == "should")
                && let Some(part) = s.args.as_ref().and_then(|a| a.get(1)).and_then(Arg::text)
            {
                d.items.push(Item::Do(action(json!({"action": "waitUntil", "until": "url", "value": part}))));
            }
        }
        "viewport" | "intercept" | "log" | "task" | "fixture" | "request" | "clearCookies" | "clearLocalStorage" | "session" | "reload" | "go" | "window" | "document" | "title" => {}
        "login" | "signIn" => d.notes.push(format!("cy.{}(…) is the project's own command: sign in with an Auth Profile instead", first.name)),
        _ => {
            let mut loc = Locator::default();
            for c in calls {
                if locate(&mut loc, c, &mut d.notes) {
                    continue;
                }
                // A Cypress chain may act more than once on the same element: .clear().type('x').
                act(Dialect::Cypress, &loc, c, d, line);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare(plan: &Plan) -> Vec<Vec<Value>> {
        plan.steps.iter().map(|s| s.actions.iter().map(|a| serde_json::to_value(a).unwrap_or(Value::Null)).collect()).collect()
    }

    #[test]
    fn a_chrome_recorder_export_becomes_steps() {
        let rec = json!({"title": "Search and report", "steps": [
            {"type": "setViewport", "width": 1280, "height": 720},
            {"type": "navigate", "url": "http://localhost:4610/tasks", "assertedEvents": [{"type": "navigation"}]},
            {"type": "click", "target": "main", "selectors": [["aria/Search tasks"], ["#q"], ["xpath///*[@id=\"q\"]"], ["pierce/#q"]], "offsetX": 3, "offsetY": 4},
            {"type": "change", "value": "milk", "selectors": [["aria/Search tasks"], ["#q"]]},
            {"type": "keyDown", "key": "Enter"}, {"type": "keyUp", "key": "Enter"},
            {"type": "change", "value": "todo", "selectors": [["aria/Status"], ["main > select"]]},
            {"type": "click", "selectors": [["aria/Run report[role=\"button\"]"], ["text/Run report"]]},
            {"type": "waitForElement", "selectors": [["#dl"]]},
            {"type": "click", "selectors": [["my-widget", "button"]]},
            {"type": "scroll", "x": 0, "y": 600},
            {"type": "navigate", "url": "http://localhost:4610/board"},
            {"type": "doubleClick", "frame": [0], "selectors": [["#card"]]}
        ]});
        let got = import("rec.json", &rec.to_string(), Some("http://localhost:4610")).unwrap();
        assert_eq!(got.source, "Chrome Recorder export");
        assert_eq!(got.plan.title, "Search and report");
        assert_eq!(got.plan.start_path, "/tasks");
        assert_eq!(got.origin.as_deref(), Some("http://localhost:4610"));
        assert_eq!(
            bare(&got.plan),
            vec![
                vec![json!({"action": "click", "selector": "#q"})],
                vec![json!({"action": "fill", "selector": "#q", "value": "milk"}), json!({"action": "press", "key": "Enter"})],
                vec![json!({"action": "select", "selector": "main > select", "value": "todo"})],
                vec![
                    json!({"action": "click", "selector": "role=button[name=\"Run report\"]"}),
                    json!({"action": "waitUntil", "until": "visible", "value": "#dl"})
                ],
                vec![json!({"action": "scroll", "by": 600.0})],
                vec![json!({"action": "goto", "path": "/board"}), json!({"action": "click", "selector": "iframe >> nth=0 >>> #card", "double": true})],
            ]
        );
        assert_eq!(got.notes.len(), 1, "{:?}", got.notes);
        assert!(got.notes[0].contains("step 10"), "{:?}", got.notes);
    }

    #[test]
    fn a_playwright_test_becomes_steps_and_checks_become_waits() {
        let spec = r#"
import { test, expect } from '@playwright/test';

test('export a report', async ({ page }) => {
  await page.goto('http://localhost:4610/tasks'); // start here
  await page.getByLabel('Search tasks').fill('milk');
  await page.getByLabel('Search tasks').press('Enter');
  await page.getByRole('combobox', { name: 'Status' }).selectOption('todo');
  await page
    .getByRole('button', { name: 'Run report' })
    .click();
  await expect(page.getByText('Report ready')).toBeVisible();
  await expect(page.locator('#count')).toHaveText('3 open');
  await expect(page.locator('#count')).toHaveCount(1);
  await page.locator('ul.tasks li').filter({ hasText: 'Buy milk' }).getByRole('checkbox').check();
  await page.frameLocator('#help').getByText('Close', { exact: true }).click();
  await page.click('text=Board');
  await page.waitForURL('**/board');
  await page.locator('#card').dragTo(page.locator('#doing'));
  await page.setInputFiles('#file', 'a.png');
  await page.keyboard.press('Escape');
});

test('another', async ({ page }) => {
  await page.goto('/other');
});
"#;
        let got = import("a.spec.ts", spec, Some("http://localhost:4610/")).unwrap();
        assert_eq!(got.source, "Playwright test");
        assert_eq!(got.plan.title, "export a report");
        assert_eq!(got.plan.start_path, "/tasks");
        let label = label_xpath("Search tasks").unwrap();
        assert_eq!(
            bare(&got.plan),
            vec![
                vec![json!({"action": "fill", "selector": label, "value": "milk"}), json!({"action": "press", "key": "Enter", "selector": label})],
                vec![json!({"action": "select", "selector": "role=combobox[name=\"Status\"]", "value": "todo"})],
                vec![
                    json!({"action": "click", "selector": "role=button[name=\"Run report\"]"}),
                    json!({"action": "waitUntil", "until": "visible", "value": "text=Report ready"}),
                    json!({"action": "waitUntil", "until": "text", "value": "3 open"}),
                ],
                vec![json!({"action": "click", "selector": "ul.tasks li:has-text(\"Buy milk\") >> role=checkbox"})],
                vec![json!({"action": "click", "selector": "#help >>> text=\"Close\""})],
                vec![json!({"action": "click", "selector": "text=Board"}), json!({"action": "waitUntil", "until": "url", "value": "/board"})],
                vec![json!({"action": "drag", "selector": "#card", "to": "#doing"})],
                vec![json!({"action": "press", "key": "Escape"})],
            ]
        );
        assert_eq!(got.notes.len(), 2, "{:?}", got.notes);
        assert!(got.notes.iter().any(|n| n.contains("file upload")));
        assert!(got.notes.iter().any(|n| n.contains("more than one test")));
    }

    #[test]
    fn test_steps_name_the_steps() {
        let spec = r#"
test('tour', async ({ page }) => {
  await page.goto('/');
  await test.step('Open the task list', async () => {
    await page.getByRole('link', { name: 'Tasks' }).click();
    await page.getByTestId('q').fill('milk');
  });
  await test.step("Run the report", async () => {
    await page.getByRole('button', { name: /run report/i }).click();
  });
});"#;
        let got = import("tour.spec.js", spec, None).unwrap();
        assert_eq!(got.plan.start_path, "/");
        assert_eq!(got.plan.steps.len(), 2);
        assert_eq!(got.plan.steps[0].narration, "Open the task list");
        assert_eq!(got.plan.steps[0].actions.len(), 2);
        assert_eq!(got.plan.steps[1].narration, "Run the report");
        assert_eq!(bare(&got.plan)[1], vec![json!({"action": "click", "selector": "role=button[name=\"run report\"]"})]);
    }

    #[test]
    fn what_follows_a_named_step_is_cut_by_the_usual_rule() {
        let spec = r#"
test('tour', async ({ page }) => {
  await test.step('Sign in', async () => {
    await page.goto('/login');
    await page.locator('#email').fill('a@b.c');
    await page.locator('#go').click();
  });
  await page.locator('#tasks').click();
  await page.locator('#run').click();
});"#;
        let got = import("tour.spec.ts", spec, None).unwrap();
        let steps = bare(&got.plan);
        assert_eq!(got.plan.start_path, "/login");
        assert_eq!(steps.len(), 3, "{steps:?}");
        assert_eq!(got.plan.steps[0].narration, "Sign in");
        assert_eq!(steps[0].len(), 2);
        assert_eq!(got.plan.steps[1].narration, "");
        assert_eq!(steps[2], vec![json!({"action": "click", "selector": "#run"})]);
    }

    #[test]
    fn a_cypress_test_becomes_steps() {
        let spec = r#"
describe('tasks', () => {
  it('filters the list', () => {
    cy.visit('https://app.example/tasks')
    cy.get('#q').clear().type('milk{enter}')
    cy.contains('button', 'Run report').click()
    cy.get('#out').should('contain', 'Report ready')
    cy.findByRole('link', { name: 'Board' }).click()
    cy.url().should('include', '/board')
    cy.get('[data-cy=card]').first().dblclick()
    cy.wait(1500)
  })
})"#;
        let got = import("tasks.cy.js", spec, None).unwrap();
        assert_eq!(got.source, "Cypress test");
        assert_eq!(got.plan.title, "filters the list");
        assert_eq!(got.plan.start_path, "/tasks");
        assert_eq!(got.origin.as_deref(), Some("https://app.example"));
        assert_eq!(
            bare(&got.plan),
            vec![
                vec![
                    json!({"action": "fill", "selector": "#q", "value": ""}),
                    json!({"action": "fill", "selector": "#q", "value": "milk"}),
                    json!({"action": "press", "key": "Enter", "selector": "#q"}),
                ],
                vec![
                    json!({"action": "click", "selector": "button:has-text(\"Run report\")"}),
                    json!({"action": "waitUntil", "until": "text", "value": "Report ready"}),
                ],
                vec![json!({"action": "click", "selector": "role=link[name=\"Board\"]"}), json!({"action": "waitUntil", "until": "url", "value": "/board"})],
                vec![json!({"action": "click", "selector": "[data-cy=card] >> nth=0", "double": true}), json!({"action": "wait", "seconds": 1.5})],
            ]
        );
        assert!(got.notes.is_empty(), "{:?}", got.notes);
    }

    #[test]
    fn what_is_not_a_recording_or_a_test_is_refused() {
        assert!(import("notes.txt", "hello", None).is_err());
        assert!(import("x.json", "{\"a\":1}", None).is_err());
        assert!(import("x.json", "{\"steps\":[{\"type\":\"setViewport\"}]}", None).is_err());
        assert!(import("page.md", "the page.title is wrong", None).is_err());
    }
}
