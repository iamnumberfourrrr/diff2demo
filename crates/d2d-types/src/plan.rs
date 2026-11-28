//! Plan v2: the editable script of a Demo. JSON-compatible with the files written by the TypeScript versions.
//! See GLOSSARY.md for Plan, Step, Action, Setup, Fingerprint.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::device::{PLATFORMS, Platform};
use crate::{Error, Result};

/// Fractions of an element's box, `[fx, fy]`, 0..1. `[0.5, 0.5]` is the centre.
pub type Point = [f64; 2];

/// Held while clicking: Cmd/Ctrl-click, Shift-click, Alt-click.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickModifier {
    Alt,
    Control,
    ControlOrMeta,
    Meta,
    Shift,
}

pub const CLICK_MODIFIERS: [&str; 5] = ["Alt", "Control", "ControlOrMeta", "Meta", "Shift"];

/// A rectangle in CSS px (`Box` in the TypeScript API).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Identifying traits of an element observed while recording.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Fingerprint {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub test_id: Option<String>,
    pub tag: String,
    /// Position in the viewport, CSS px, when last seen.
    #[serde(rename = "box")]
    pub rect: Rect,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitCondition {
    #[serde(rename = "visible")]
    Visible,
    #[serde(rename = "hidden")]
    Hidden,
    #[serde(rename = "text")]
    Text,
    #[serde(rename = "url")]
    Url,
    #[serde(rename = "network-idle")]
    NetworkIdle,
}

pub const WAIT_CONDITIONS: [&str; 5] = ["visible", "hidden", "text", "url", "network-idle"];

/// Selector syntax: CSS, `text=…`, `role=button[name="Save"]`, or any Playwright-style selector.
/// `frame-selector >>> inner-selector` enters an iframe; chains may repeat.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Action {
    Goto {
        path: String,
    },
    #[serde(rename_all = "camelCase")]
    Click {
        selector: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        fingerprint: Option<Fingerprint>,
        /// Where on the element the cursor points; default centre.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        at: Option<Point>,
        /// Wait for this selector to be visible after the action.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wait_for: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        modifiers: Option<Vec<ClickModifier>>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        double: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    Hover {
        selector: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        fingerprint: Option<Fingerprint>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        at: Option<Point>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wait_for: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Highlight {
        selector: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        fingerprint: Option<Fingerprint>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        at: Option<Point>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wait_for: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Fill {
        selector: String,
        value: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        fingerprint: Option<Fingerprint>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        at: Option<Point>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wait_for: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Select {
        selector: String,
        value: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        fingerprint: Option<Fingerprint>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        at: Option<Point>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wait_for: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Press {
        key: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        selector: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        fingerprint: Option<Fingerprint>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        at: Option<Point>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wait_for: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Scroll {
        #[serde(skip_serializing_if = "Option::is_none", default)]
        by: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        selector: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        fingerprint: Option<Fingerprint>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        at: Option<Point>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wait_for: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Drag {
        selector: String,
        to: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        to_fingerprint: Option<Fingerprint>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        to_at: Option<Point>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        fingerprint: Option<Fingerprint>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        at: Option<Point>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wait_for: Option<String>,
    },
    /// Pause: a fixed number of seconds, or until the Step's Narration has finished (`until: "narration"`).
    /// `cut`: the paused time is left out of the video.
    Wait {
        #[serde(skip_serializing_if = "Option::is_none", default)]
        seconds: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        until: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        cut: Option<bool>,
    },
    /// Wait until the page reaches a state; `cut` leaves the waiting out of the video.
    #[serde(rename_all = "camelCase")]
    WaitUntil {
        until: WaitCondition,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        value: Option<String>,
        /// Seconds, default 30.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        timeout: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        cut: Option<bool>,
    },
}

pub const ACTION_NAMES: [&str; 11] = [
    "goto", "click", "hover", "highlight", "fill", "select", "press", "scroll", "drag", "wait", "waitUntil",
];

impl Action {
    /// The JSON name of the action: `click`, `waitUntil`, …
    pub fn name(&self) -> &'static str {
        match self {
            Action::Goto { .. } => "goto",
            Action::Click { .. } => "click",
            Action::Hover { .. } => "hover",
            Action::Highlight { .. } => "highlight",
            Action::Fill { .. } => "fill",
            Action::Select { .. } => "select",
            Action::Press { .. } => "press",
            Action::Scroll { .. } => "scroll",
            Action::Drag { .. } => "drag",
            Action::Wait { .. } => "wait",
            Action::WaitUntil { .. } => "waitUntil",
        }
    }

    /// The selector the Action targets, when it has one.
    pub fn selector(&self) -> Option<&str> {
        match self {
            Action::Click { selector, .. }
            | Action::Hover { selector, .. }
            | Action::Highlight { selector, .. }
            | Action::Fill { selector, .. }
            | Action::Select { selector, .. }
            | Action::Drag { selector, .. } => Some(selector),
            Action::Press { selector, .. } | Action::Scroll { selector, .. } => selector.as_deref(),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Step {
    pub narration: String,
    pub actions: Vec<Action>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub version: u8,
    pub title: String,
    /// What the Plan is filmed on (ADR 0013). Absent: `web`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub platform: Option<Platform>,
    /// Path (relative to the base URL) or absolute URL where filming starts.
    pub start_path: String,
    /// Run before filming; never narrated or shown.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub setup: Option<Vec<Action>>,
    pub steps: Vec<Step>,
}

impl Plan {
    pub fn new(title: impl Into<String>, start_path: impl Into<String>) -> Self {
        Plan { version: 2, title: title.into(), platform: None, start_path: start_path.into(), setup: None, steps: vec![] }
    }

    /// What the Plan is filmed on; `web` when it does not say.
    pub fn platform(&self) -> Platform {
        self.platform.unwrap_or_default()
    }
}

/// Setup and every Action before Action `action` of Step `step` (-1 = Setup); `action` may be the Step's length.
pub fn actions_before(plan: &Plan, step: i64, action: usize) -> Vec<Action> {
    let setup = plan.setup.as_deref().unwrap_or(&[]);
    if step < 0 {
        return setup.iter().take(action).cloned().collect();
    }
    let step = step as usize;
    let mut out: Vec<Action> = setup.to_vec();
    out.extend(plan.steps.iter().take(step).flat_map(|s| s.actions.iter().cloned()));
    if let Some(s) = plan.steps.get(step) {
        out.extend(s.actions.iter().take(action).cloned());
    }
    out
}

/// A taught Action that continues the previous one, merged into it: the second press of a double-click, or more
/// wheel turns of the same page scroll (Teach sends each as it happens). `None` when `next` stands on its own.
fn continued(prev: Option<&Action>, next: &Action) -> Option<Action> {
    match (prev?, next) {
        (
            Action::Click { selector: ps, double: pd, .. },
            Action::Click { selector: ns, double: Some(true), .. },
        ) if ps == ns && !pd.unwrap_or(false) => {
            let mut merged = prev?.clone();
            if let Action::Click { double, .. } = &mut merged {
                *double = Some(true);
            }
            Some(merged)
        }
        (
            Action::Scroll { by: Some(pb), selector: None, .. },
            Action::Scroll { by: Some(nb), selector: None, .. },
        ) if pb.signum() == nb.signum() => {
            let mut merged = prev?.clone();
            if let Action::Scroll { by, .. } = &mut merged {
                *by = Some(pb + nb);
            }
            Some(merged)
        }
        _ => None,
    }
}

/// `list` with taught Actions appended, each continuing one merged into the Action before it.
pub fn append_taught(list: &[Action], taught: &[Action]) -> Vec<Action> {
    let mut out = list.to_vec();
    for a in taught {
        match continued(out.last(), a) {
            Some(m) => *out.last_mut().expect("continued implies a previous Action") = m,
            None => out.push(a.clone()),
        }
    }
    out
}

fn is_point(v: &Value) -> bool {
    matches!(v, Value::Array(a) if a.len() == 2 && a.iter().all(|n| n.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n))))
}

fn is_str(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::String(_)))
}

/// Problems with one Action, as human-readable strings prefixed by `at`.
fn check_action(v: &Value, at: &str, platform: Platform) -> Vec<String> {
    let Some(a) = v.as_object() else { return vec![format!("{at}: not an object")] };
    let name = a.get("action").and_then(Value::as_str);
    let Some(name) = name.filter(|n| ACTION_NAMES.contains(n)) else {
        let shown = a.get("action").map(|n| n.to_string()).unwrap_or_else(|| "undefined".into());
        return vec![format!("{at}: unknown action {shown} (allowed: {})", ACTION_NAMES.join(", "))];
    };
    if platform.refused_actions().contains(&name) {
        return vec![format!("{at}: \"{name}\" has no meaning on {} (a touch screen)", platform.name())];
    }
    let mut errs = Vec::new();
    let mut need = |k: &str, allow_empty: bool| match a.get(k) {
        Some(Value::String(s)) if allow_empty || !s.trim().is_empty() => {}
        _ => errs.push(format!("{at}: \"{name}\" needs string \"{k}\"")),
    };
    let mut extra: Vec<String> = Vec::new();
    match name {
        "goto" => need("path", false),
        "click" => {
            need("selector", false);
            if let Some(m) = a.get("modifiers")
                && !matches!(m, Value::Array(l) if l.iter().all(|x| x.as_str().is_some_and(|s| CLICK_MODIFIERS.contains(&s))))
            {
                extra.push(format!("{at}: \"modifiers\" must be an array of {}", CLICK_MODIFIERS.join(", ")));
            }
            if a.get("double").is_some_and(|d| !d.is_boolean()) {
                extra.push(format!("{at}: \"double\" must be true or false"));
            }
        }
        "hover" | "highlight" => need("selector", false),
        "fill" | "select" => {
            need("selector", false);
            need("value", true);
        }
        "press" => {
            need("key", false);
            if a.contains_key("selector") {
                need("selector", false);
            }
        }
        "scroll" => {
            if a.contains_key("selector") {
                need("selector", false);
            }
            if a.get("by").is_some_and(|b| !b.is_number()) {
                extra.push(format!("{at}: \"by\" must be a number"));
            }
        }
        "drag" => {
            need("selector", false);
            need("to", false);
            if a.get("toAt").is_some_and(|p| !is_point(p)) {
                extra.push(format!("{at}: \"toAt\" must be [fx, fy] within 0..1"));
            }
        }
        "wait" => {
            if a.get("seconds").is_some_and(|s| !s.as_f64().is_some_and(|n| n >= 0.0)) {
                extra.push(format!("{at}: \"seconds\" must be a number >= 0"));
            }
            if a.get("until").is_some_and(|u| u.as_str() != Some("narration")) {
                extra.push(format!("{at}: \"until\" may only be \"narration\""));
            }
            if a.get("cut").is_some_and(|c| !c.is_boolean()) {
                extra.push(format!("{at}: \"cut\" must be true or false"));
            }
            if a.get("cut") == Some(&Value::Bool(true)) && a.get("until").and_then(Value::as_str) == Some("narration") {
                extra.push(format!("{at}: a wait \"until narration\" can't be cut: the Narration is heard over it"));
            }
        }
        "waitUntil" => {
            let until = a.get("until").and_then(Value::as_str);
            if !until.is_some_and(|u| WAIT_CONDITIONS.contains(&u)) {
                extra.push(format!("{at}: \"until\" must be one of {}", WAIT_CONDITIONS.join(", ")));
            } else if until != Some("network-idle") {
                need("value", false);
            }
            if a.get("timeout").is_some_and(|t| !t.as_f64().is_some_and(|n| n > 0.0)) {
                extra.push(format!("{at}: \"timeout\" must be a number of seconds > 0"));
            }
            if a.get("cut").is_some_and(|c| !c.is_boolean()) {
                extra.push(format!("{at}: \"cut\" must be true or false"));
            }
        }
        _ => {}
    }
    if platform.is_native() && a.contains_key("modifiers") {
        extra.push(format!("{at}: \"modifiers\" have no meaning on {}", platform.name()));
    }
    errs.extend(extra);
    if a.get("at").is_some_and(|p| !is_point(p)) {
        errs.push(format!("{at}: \"at\" must be [fx, fy] within 0..1"));
    }
    if a.get("waitFor").is_some_and(|w| !w.is_string()) {
        errs.push(format!("{at}: \"waitFor\" must be a selector string"));
    }
    errs
}

/// Errors with one message listing every problem. `draft`: a Plan still being written in the Studio, which may
/// have no Steps yet and Steps without Narration.
pub fn validate_plan(input: &Value, draft: bool) -> Result<Plan> {
    let empty = serde_json::Map::new();
    let p = input.as_object().unwrap_or(&empty);
    let steps = p.get("steps");
    if !p.contains_key("version")
        && matches!(steps, Some(Value::Array(s)) if s.iter().any(|s| s.get("say").is_some()))
    {
        return Err(Error::new(
            "This is a v1 plan (steps use \"say\"). diff2demo reads Plan v2 only: see \"Plan v2\" in the README",
        ));
    }
    let mut errs: Vec<String> = Vec::new();
    let platform = match p.get("platform") {
        None | Some(Value::Null) => Platform::Web,
        Some(v) => match v.as_str().and_then(Platform::parse) {
            Some(pl) => pl,
            None => {
                errs.push(format!("\"platform\" must be one of {}", PLATFORMS.join(", ")));
                Platform::Web
            }
        },
    };
    if p.get("version").and_then(Value::as_u64) != Some(2) {
        errs.push("\"version\" must be 2".into());
    }
    if !p.get("title").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty()) {
        errs.push("\"title\" is required".into());
    }
    if !is_str(p.get("startPath")) {
        errs.push("\"startPath\" is required".into());
    }
    if let Some(setup) = p.get("setup") {
        match setup {
            Value::Array(l) => {
                for (j, a) in l.iter().enumerate() {
                    errs.extend(check_action(a, &format!("setup[{j}]"), platform));
                }
            }
            _ => errs.push("\"setup\" must be an array of actions".into()),
        }
    }
    match steps {
        Some(Value::Array(l)) if draft || !l.is_empty() => {
            for (i, s) in l.iter().enumerate() {
                let w = format!("steps[{i}]");
                let narr = s.get("narration").and_then(Value::as_str);
                if narr.is_none_or(|n| !draft && n.trim().is_empty()) {
                    errs.push(format!("{w}: \"narration\" is required"));
                }
                match s.get("actions") {
                    Some(Value::Array(acts)) => {
                        for (j, a) in acts.iter().enumerate() {
                            errs.extend(check_action(a, &format!("{w}.actions[{j}]"), platform));
                        }
                    }
                    _ => errs.push(format!("{w}: \"actions\" must be an array")),
                }
            }
        }
        _ => errs.push("\"steps\" must be a non-empty array".into()),
    }
    if !errs.is_empty() {
        return Err(Error(format!("Invalid plan:\n  {}", errs.join("\n  "))));
    }
    serde_json::from_value(input.clone()).map_err(|e| Error(format!("Invalid plan:\n  {e}")))
}

/// The first JSON object in model output (tolerates prose or code fences around it).
pub fn extract_json(text: &str) -> Result<Value> {
    match (text.find('{'), text.rfind('}')) {
        (Some(s), Some(e)) if e >= s => Ok(serde_json::from_str(&text[s..=e])?),
        _ => Err(Error(format!("No JSON object in model output:\n{}", text.chars().take(2000).collect::<String>()))),
    }
}

pub fn parse_plan(text: &str) -> Result<Plan> {
    validate_plan(&extract_json(text)?, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn existing_plan_files_round_trip() {
        let v = json!({
            "version": 2, "title": "t", "startPath": "/",
            "steps": [{"narration": "n", "actions": [
                {"action": "click", "selector": "#a", "at": [0.5, 0.5], "modifiers": ["Shift"]},
                {"action": "waitUntil", "until": "network-idle", "cut": true},
                {"action": "wait", "until": "narration"},
                {"action": "drag", "selector": "#a", "to": "#b", "toAt": [0.1, 0.9]}
            ]}]
        });
        let plan = validate_plan(&v, false).unwrap();
        assert_eq!(serde_json::to_value(&plan).unwrap(), v);
    }

    #[test]
    fn problems_are_listed_together() {
        let v = json!({"version": 1, "title": "", "steps": [{"narration": "", "actions": [{"action": "dance"}]}]});
        let e = validate_plan(&v, false).unwrap_err().0;
        assert!(e.contains("\"version\" must be 2") && e.contains("\"title\" is required"));
        assert!(e.contains("unknown action \"dance\"") && e.contains("steps[0]: \"narration\" is required"));
    }

    #[test]
    fn a_cut_wait_until_narration_is_refused() {
        let v = json!({"version": 2, "title": "t", "startPath": "/",
            "steps": [{"narration": "n", "actions": [{"action": "wait", "until": "narration", "cut": true}]}]});
        assert!(validate_plan(&v, false).unwrap_err().0.contains("can't be cut"));
    }

    #[test]
    fn taught_actions_merge_double_clicks_and_wheel_turns() {
        let click = |double| Action::Click {
            selector: "#a".into(), fingerprint: None, at: None, wait_for: None, modifiers: None, double,
        };
        let scroll = |by| Action::Scroll { by: Some(by), selector: None, fingerprint: None, at: None, wait_for: None };
        let out = append_taught(&[click(None)], &[click(Some(true)), scroll(100.0), scroll(50.0), scroll(-20.0)]);
        assert_eq!(out, vec![click(Some(true)), scroll(150.0), scroll(-20.0)]);
    }

    #[test]
    fn actions_before_reads_setup_then_steps() {
        let goto = |p: &str| Action::Goto { path: p.into() };
        let mut plan = Plan::new("t", "/");
        plan.setup = Some(vec![goto("/s")]);
        plan.steps = vec![
            Step { narration: "a".into(), actions: vec![goto("/1"), goto("/2")] },
            Step { narration: "b".into(), actions: vec![goto("/3")] },
        ];
        assert_eq!(actions_before(&plan, -1, 1), vec![goto("/s")]);
        assert_eq!(actions_before(&plan, 1, 1), vec![goto("/s"), goto("/1"), goto("/2"), goto("/3")]);
    }

    #[test]
    fn native_platforms_refuse_hover_select_and_modifiers() {
        let v = json!({"version": 2, "title": "t", "startPath": "", "platform": "android",
            "steps": [{"narration": "n", "actions": [
                {"action": "hover", "selector": "#a"},
                {"action": "click", "selector": "#a", "modifiers": ["Shift"]},
                {"action": "click", "selector": "id=save"}
            ]}]});
        let e = validate_plan(&v, false).unwrap_err().0;
        assert!(e.contains("actions[0]: \"hover\" has no meaning on android"), "{e}");
        assert!(e.contains("actions[1]: \"modifiers\" have no meaning on android"), "{e}");
        assert!(!e.contains("actions[2]"), "{e}");
    }

    #[test]
    fn platform_round_trips_and_defaults_to_web() {
        let v = json!({"version": 2, "title": "t", "startPath": "", "platform": "ios",
            "steps": [{"narration": "n", "actions": [{"action": "click", "selector": "text=Buy"}]}]});
        let plan = validate_plan(&v, false).unwrap();
        assert_eq!(plan.platform(), Platform::Ios);
        assert_eq!(serde_json::to_value(&plan).unwrap(), v);
        assert_eq!(Plan::new("t", "/").platform(), Platform::Web);
        let bad = json!({"version": 2, "title": "t", "startPath": "", "platform": "windows", "steps": []});
        assert!(validate_plan(&bad, true).unwrap_err().0.contains("\"platform\" must be one of"));
    }

    #[test]
    fn draft_allows_empty_steps() {
        let v = json!({"version": 2, "title": "t", "startPath": "/", "steps": []});
        assert!(validate_plan(&v, true).is_ok());
        assert!(validate_plan(&v, false).is_err());
    }
}
