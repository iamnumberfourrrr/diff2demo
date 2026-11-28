//! Port of `packages/studio/src/lib/plan.ts`: the Plan editor's pure logic. Action kinds and their labels, the
//! technical notation and plain-words descriptions of an Action, the list edits on Steps and Actions, and the
//! action-by-action rows of a Repair. No DOM here, so the host tests cover all of it.
//!
//! Public API (mirrors the TS exports; `step` is `i32` with `-1` naming the Setup, as in the TS):
//! - `ActionKind` (`ACTION_KINDS`, `.name()`, `.label()`), `kind_of(&Action)`, `default_action(kind, selector)`,
//!   `change_kind(&Action, kind)`.
//! - `wait_condition_label`, `click_modifier_label`, `CLICK_MODIFIERS`.
//! - `action_notation(&Action)`, `describe_action(&Action)`.
//! - `actions_of(&Plan, step)`, `set_actions(&Plan, step, Vec<Action>)`, `set_narration(&Plan, step, &str)`,
//!   `add_step(&Plan)`, `remove_step(&Plan, step)`, `move_step(&Plan, step, dir)`, `replace_at`, `remove_at`, `move_in`.
//! - `append_actions(&Plan, step, &[Action])`, `retarget_action(&Plan, step, action, RetargetField, selector, fp)`.
//! - `repair_side(&StepOrActions)`, `repair_rows(&StepOrActions, &StepOrActions) -> Vec<RepairRow>`.

use d2d_api::StepOrActions;
use d2d_types::plan::{append_taught, Action, ClickModifier, Fingerprint, Plan, Step, WaitCondition};

/// The kinds the editor offers. `Wait` covers both fixed seconds and until-narration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    Goto,
    Click,
    Hover,
    Highlight,
    Fill,
    Select,
    Press,
    Scroll,
    Drag,
    Wait,
    WaitUntil,
}

pub const ACTION_KINDS: [ActionKind; 11] = [
    ActionKind::Goto,
    ActionKind::Click,
    ActionKind::Hover,
    ActionKind::Highlight,
    ActionKind::Fill,
    ActionKind::Select,
    ActionKind::Press,
    ActionKind::Scroll,
    ActionKind::Drag,
    ActionKind::Wait,
    ActionKind::WaitUntil,
];

impl ActionKind {
    /// The JSON name, which is also the `action` tag of the Action.
    pub fn name(self) -> &'static str {
        match self {
            ActionKind::Goto => "goto",
            ActionKind::Click => "click",
            ActionKind::Hover => "hover",
            ActionKind::Highlight => "highlight",
            ActionKind::Fill => "fill",
            ActionKind::Select => "select",
            ActionKind::Press => "press",
            ActionKind::Scroll => "scroll",
            ActionKind::Drag => "drag",
            ActionKind::Wait => "wait",
            ActionKind::WaitUntil => "waitUntil",
        }
    }

    /// The label the kind menu shows (`ACTION_LABEL` in the TS).
    pub fn label(self) -> &'static str {
        match self {
            ActionKind::Goto => "Go to",
            ActionKind::Click => "Click",
            ActionKind::Hover => "Hover",
            ActionKind::Highlight => "Highlight",
            ActionKind::Fill => "Fill",
            ActionKind::Select => "Select option",
            ActionKind::Press => "Press key",
            ActionKind::Scroll => "Scroll",
            ActionKind::Drag => "Drag",
            ActionKind::Wait => "Wait",
            ActionKind::WaitUntil => "Wait until",
        }
    }
}

/// The kind of an Action.
pub fn kind_of(a: &Action) -> ActionKind {
    match a {
        Action::Goto { .. } => ActionKind::Goto,
        Action::Click { .. } => ActionKind::Click,
        Action::Hover { .. } => ActionKind::Hover,
        Action::Highlight { .. } => ActionKind::Highlight,
        Action::Fill { .. } => ActionKind::Fill,
        Action::Select { .. } => ActionKind::Select,
        Action::Press { .. } => ActionKind::Press,
        Action::Scroll { .. } => ActionKind::Scroll,
        Action::Drag { .. } => ActionKind::Drag,
        Action::Wait { .. } => ActionKind::Wait,
        Action::WaitUntil { .. } => ActionKind::WaitUntil,
    }
}

/// `WAIT_CONDITION_LABEL`: how a wait condition reads after "Wait until".
pub fn wait_condition_label(c: WaitCondition) -> &'static str {
    match c {
        WaitCondition::Visible => "an element appears",
        WaitCondition::Hidden => "an element disappears",
        WaitCondition::Text => "text appears",
        WaitCondition::Url => "the URL contains",
        WaitCondition::NetworkIdle => "the network is idle",
    }
}

/// Modifier keys the click editor offers; ControlOrMeta follows the author's OS.
pub const CLICK_MODIFIERS: [ClickModifier; 5] = [
    ClickModifier::ControlOrMeta,
    ClickModifier::Shift,
    ClickModifier::Alt,
    ClickModifier::Control,
    ClickModifier::Meta,
];

/// `CLICK_MODIFIER_LABEL`.
pub fn click_modifier_label(m: ClickModifier) -> &'static str {
    match m {
        ClickModifier::ControlOrMeta => "Cmd/Ctrl",
        ClickModifier::Shift => "Shift",
        ClickModifier::Alt => "Alt/Option",
        ClickModifier::Control => "Control",
        ClickModifier::Meta => "Cmd/Windows",
    }
}

/// A new Action of `kind`, aimed at `selector` where the kind has one (`defaultAction`).
pub fn default_action(kind: ActionKind, selector: &str) -> Action {
    match kind {
        ActionKind::Goto => Action::Goto { path: "/".into() },
        ActionKind::Click => Action::Click {
            selector: selector.into(),
            fingerprint: None,
            at: None,
            wait_for: None,
            modifiers: None,
            double: None,
        },
        ActionKind::Hover => Action::Hover { selector: selector.into(), fingerprint: None, at: None, wait_for: None },
        ActionKind::Highlight => {
            Action::Highlight { selector: selector.into(), fingerprint: None, at: None, wait_for: None }
        }
        ActionKind::Fill => Action::Fill {
            selector: selector.into(),
            value: String::new(),
            fingerprint: None,
            at: None,
            wait_for: None,
        },
        ActionKind::Select => Action::Select {
            selector: selector.into(),
            value: String::new(),
            fingerprint: None,
            at: None,
            wait_for: None,
        },
        ActionKind::Press => {
            Action::Press { key: "Enter".into(), selector: None, fingerprint: None, at: None, wait_for: None }
        }
        ActionKind::Scroll => Action::Scroll { by: None, selector: None, fingerprint: None, at: None, wait_for: None },
        ActionKind::Drag => Action::Drag {
            selector: selector.into(),
            to: String::new(),
            to_fingerprint: None,
            to_at: None,
            fingerprint: None,
            at: None,
            wait_for: None,
        },
        ActionKind::Wait => Action::Wait { seconds: Some(1.0), until: None, cut: None },
        // Waiting is usually dead air: left out of the video unless the author wants it seen.
        ActionKind::WaitUntil => Action::WaitUntil {
            until: WaitCondition::Visible,
            value: Some(selector.into()),
            timeout: None,
            cut: Some(true),
        },
    }
}

/// Switch an Action's kind, keeping its selector when it has one.
pub fn change_kind(a: &Action, kind: ActionKind) -> Action {
    if a.name() == kind.name() {
        return a.clone();
    }
    default_action(kind, a.selector().unwrap_or(""))
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.is_empty())
}

fn join_modifiers(m: &[ClickModifier]) -> String {
    m.iter().map(|m| click_modifier_label(*m)).collect::<Vec<_>>().join("+")
}

/// One-line technical notation with selectors, for comparing a Repair with what it replaces.
pub fn action_notation(a: &Action) -> String {
    match a {
        Action::Goto { path } => format!("Go to {path}"),
        Action::Click { selector, modifiers, double, .. } => {
            let held = match modifiers.as_deref() {
                Some(m) if !m.is_empty() => format!(" [{}]", join_modifiers(m)),
                _ => String::new(),
            };
            let verb = if double.unwrap_or(false) { "Double-click" } else { "Click" };
            format!("{verb} {selector}{held}")
        }
        Action::Hover { selector, .. } => format!("{} {selector}", ActionKind::Hover.label()),
        Action::Highlight { selector, .. } => format!("{} {selector}", ActionKind::Highlight.label()),
        Action::Fill { selector, value, .. } => format!("Fill {selector} with \"{value}\""),
        Action::Select { selector, value, .. } => format!("Select \"{value}\" in {selector}"),
        Action::Press { key, .. } => format!("Press {key}"),
        Action::Scroll { by, selector, .. } => match (non_empty(selector.as_deref()), by) {
            (Some(s), _) => format!("Scroll {s}"),
            (None, None) => "Scroll the page".into(),
            (None, Some(by)) => format!("Scroll {by} px"),
        },
        Action::Drag { selector, to, .. } => format!("Drag {selector} to {to}"),
        Action::Wait { seconds, until, cut } => {
            if until.as_deref() == Some("narration") {
                "Wait for the Narration".into()
            } else {
                let cut = if cut.unwrap_or(false) { " (cut)" } else { "" };
                format!("Wait {} s{cut}", seconds.unwrap_or(0.0))
            }
        }
        Action::WaitUntil { until, value, cut, .. } => {
            let value = non_empty(value.as_deref()).map(|v| format!(" {v}")).unwrap_or_default();
            let cut = if cut.unwrap_or(false) { " (cut)" } else { "" };
            format!("Wait until {}{value}{cut}", wait_condition_label(*until))
        }
    }
}

/// The Fingerprint an Action carries, when it has a selector.
pub fn fingerprint_of(a: &Action) -> Option<&Fingerprint> {
    match a {
        Action::Click { fingerprint, .. }
        | Action::Hover { fingerprint, .. }
        | Action::Highlight { fingerprint, .. }
        | Action::Fill { fingerprint, .. }
        | Action::Select { fingerprint, .. }
        | Action::Press { fingerprint, .. }
        | Action::Scroll { fingerprint, .. }
        | Action::Drag { fingerprint, .. } => fingerprint.as_ref(),
        _ => None,
    }
}

/// Role names as the author reads them (`ROLE_WORDS`); a role not listed is shown as it is.
fn role_word(role: &str) -> &str {
    const ROLE_WORDS: [(&str, &str); 13] = [
        ("button", "button"),
        ("link", "link"),
        ("textbox", "field"),
        ("searchbox", "search field"),
        ("combobox", "dropdown"),
        ("checkbox", "checkbox"),
        ("radio", "option"),
        ("tab", "tab"),
        ("menuitem", "menu item"),
        ("heading", "heading"),
        ("img", "image"),
        ("switch", "switch"),
        ("option", "option"),
    ];
    ROLE_WORDS.iter().find(|(k, _)| *k == role).map_or(role, |(_, v)| v)
}

/// `name="…"` or `text="…"` anywhere in `inner` (an escaped quote before the value is allowed), the leftmost match
/// first. The TS regex is `/(?:name|text)=\\?"([^"\\]+)/`.
fn quoted_name(inner: &str) -> Option<&str> {
    for (i, _) in inner.char_indices() {
        let rest = &inner[i..];
        let Some(after) = rest.strip_prefix("name=").or_else(|| rest.strip_prefix("text=")) else {
            continue;
        };
        let after = after.strip_prefix('\\').unwrap_or(after);
        if let Some(body) = after.strip_prefix('"') {
            let end = body.find(|c: char| c == '"' || c == '\\').unwrap_or(body.len());
            if end > 0 {
                return Some(&body[..end]);
            }
        }
    }
    None
}

/// `text=…` as the whole selector (`/^text=(.+)$/`): nothing after it may be a line break.
fn text_selector(inner: &str) -> Option<&str> {
    let t = inner.strip_prefix("text=")?;
    (!t.is_empty() && !t.contains(['\n', '\r', '\u{2028}', '\u{2029}'])).then_some(t)
}

/// `data-testid="…"` (or `data-test`, `data-qa`) anywhere in `inner` (`/data-(?:testid|test|qa)="?([^"\]]+)/`).
fn test_id(inner: &str) -> Option<&str> {
    for (i, _) in inner.match_indices("data-") {
        let rest = &inner[i + "data-".len()..];
        for word in ["testid", "test", "qa"] {
            let Some(after) = rest.strip_prefix(word).and_then(|a| a.strip_prefix('=')) else {
                continue;
            };
            let body = after.strip_prefix('"').unwrap_or(after);
            let end = body.find(|c: char| c == '"' || c == ']').unwrap_or(body.len());
            if end > 0 {
                return Some(&body[..end]);
            }
        }
    }
    None
}

/// Underscores and dashes read as spaces; a run of them is one space (`replace(/[-_]+/g, ' ')`).
fn spaced(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_run = false;
    for c in s.chars() {
        if c == '-' || c == '_' {
            if !in_run {
                out.push(' ');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out
}

/// The element an Action points at, in the words on screen: the Fingerprint's name or text, else readable bits of
/// its selector (`elementWords`).
fn element_words(selector: Option<&str>, fp: Option<&Fingerprint>) -> String {
    let name = fp.and_then(|f| f.name.as_deref().or(f.text.as_deref())).filter(|n| !n.is_empty());
    let role = fp.and_then(|f| f.role.as_deref()).filter(|r| !r.is_empty()).map(role_word);
    if let Some(name) = name {
        return match role {
            Some(role) => format!("the \"{name}\" {role}"),
            None => format!("\"{name}\""),
        };
    }
    let sel = selector.unwrap_or("");
    let inner = sel.rsplit(" >>> ").next().unwrap_or(sel);
    if let Some(quoted) = quoted_name(inner).or_else(|| text_selector(inner)) {
        return format!("\"{quoted}\"");
    }
    if let Some(id) = test_id(inner) {
        return format!("the {} element", spaced(id));
    }
    if let Some(id) = fp.and_then(|f| f.test_id.as_deref()).filter(|s| !s.is_empty()) {
        return format!("the {} element", spaced(id));
    }
    match role {
        Some(role) => format!("the {role}"),
        None => "the element".into(),
    }
}

/// Plain words for an Action, as the author would say it: never a selector when the element has a name.
pub fn describe_action(a: &Action) -> String {
    let what = match a.selector() {
        Some(sel) => element_words(Some(sel), fingerprint_of(a)),
        None => String::new(),
    };
    match a {
        Action::Goto { path } => format!("Go to {path}"),
        Action::Click { modifiers, double, .. } => {
            let dbl = double.unwrap_or(false);
            let verb = if dbl { "double-click" } else { "click" };
            let held = match modifiers.as_deref() {
                Some(m) if !m.is_empty() => format!("{}-{verb}", join_modifiers(m)),
                _ => String::from(if dbl { "Double-click" } else { "Click" }),
            };
            format!("{held} {what}")
        }
        Action::Hover { .. } => format!("Point at {what}"),
        Action::Highlight { .. } => format!("Highlight {what}"),
        Action::Fill { value, .. } if value.is_empty() => format!("Clear {what}"),
        Action::Fill { value, .. } => format!("Type \"{value}\" into {what}"),
        Action::Select { value, .. } => format!("Choose \"{value}\" in {what}"),
        Action::Press { key, selector, .. } => match non_empty(selector.as_deref()) {
            Some(_) => format!("Press {key} in {what}"),
            None => format!("Press {key}"),
        },
        Action::Scroll { by, selector, .. } => {
            if non_empty(selector.as_deref()).is_some() {
                format!("Scroll to {what}")
            } else {
                let dir = if by.is_some_and(|b| b < 0.0) { "up" } else { "down" };
                format!("Scroll {dir} the page")
            }
        }
        Action::Drag { to, to_fingerprint, .. } => {
            format!("Drag {what} onto {}", element_words(Some(to), to_fingerprint.as_ref()))
        }
        Action::Wait { seconds, until, cut } => {
            if until.as_deref() == Some("narration") {
                "Wait for the Narration to finish".into()
            } else {
                let cut = if cut.unwrap_or(false) { ", cut from the video" } else { "" };
                format!("Wait {} s{cut}", seconds.unwrap_or(0.0))
            }
        }
        Action::WaitUntil { until, value, cut, .. } => {
            let cut = if cut.unwrap_or(false) { ", cut from the video" } else { "" };
            let v = value.as_deref().unwrap_or("");
            match until {
                WaitCondition::Visible => format!("Wait until {} appears{cut}", element_words(Some(v), None)),
                WaitCondition::Hidden => format!("Wait until {} disappears{cut}", element_words(Some(v), None)),
                WaitCondition::Text => format!("Wait until \"{v}\" appears{cut}"),
                WaitCondition::Url => format!("Wait until the address contains {v}{cut}"),
                WaitCondition::NetworkIdle => format!("Wait until the page settles{cut}"),
            }
        }
    }
}

/// A Step index as the editor uses it: `-1` is the Setup, so only a non-negative value names a Step.
fn index(step: i32) -> Option<usize> {
    usize::try_from(step).ok()
}

/// Actions of a Step; step -1 is the Setup.
pub fn actions_of(plan: &Plan, step: i32) -> Vec<Action> {
    match index(step) {
        None => plan.setup.clone().unwrap_or_default(),
        Some(i) => plan.steps.get(i).map(|s| s.actions.clone()).unwrap_or_default(),
    }
}

/// Replaces item `i` of `list`; an index past the end leaves the list as it is.
pub fn replace_at<T: Clone>(list: &[T], i: usize, item: T) -> Vec<T> {
    let mut out = list.to_vec();
    if let Some(slot) = out.get_mut(i) {
        *slot = item;
    }
    out
}

/// `list` without item `i`.
pub fn remove_at<T: Clone>(list: &[T], i: usize) -> Vec<T> {
    list.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, x)| x.clone()).collect()
}

/// `list` with item `i` swapped with its neighbour: `dir` is -1 (up) or 1 (down). No neighbour, no change.
pub fn move_in<T: Clone>(list: &[T], i: usize, dir: i32) -> Vec<T> {
    let mut out = list.to_vec();
    if let Some(j) = i.checked_add_signed(dir as isize) {
        if i < out.len() && j < out.len() {
            out.swap(i, j);
        }
    }
    out
}

/// The Plan with `step`'s Actions replaced (the Setup when `step` is -1). A Step that does not exist changes nothing.
pub fn set_actions(plan: &Plan, step: i32, actions: Vec<Action>) -> Plan {
    let mut next = plan.clone();
    match index(step) {
        None => next.setup = Some(actions),
        Some(i) => {
            if let Some(s) = next.steps.get_mut(i) {
                s.actions = actions;
            }
        }
    }
    next
}

/// The Plan with `step`'s Narration replaced. A Step that does not exist changes nothing.
pub fn set_narration(plan: &Plan, step: i32, narration: &str) -> Plan {
    let mut next = plan.clone();
    if let Some(s) = index(step).and_then(|i| next.steps.get_mut(i)) {
        s.narration = narration.into();
    }
    next
}

/// The Plan with a blank Step (no Narration, no Actions) at the end.
pub fn add_step(plan: &Plan) -> Plan {
    let mut next = plan.clone();
    next.steps.push(Step { narration: String::new(), actions: Vec::new() });
    next
}

/// The Plan without Step `step`.
pub fn remove_step(plan: &Plan, step: i32) -> Plan {
    let mut next = plan.clone();
    if let Some(i) = index(step) {
        next.steps = remove_at(&plan.steps, i);
    }
    next
}

/// The Plan with Step `step` moved one place: `dir` is -1 (up) or 1 (down).
pub fn move_step(plan: &Plan, step: i32, dir: i32) -> Plan {
    let mut next = plan.clone();
    if let Some(i) = index(step) {
        next.steps = move_in(&plan.steps, i, dir);
    }
    next
}

/// A Repair side as narration plus Actions; a Setup side has no narration (`repairSide`).
pub fn repair_side(x: &StepOrActions) -> (Option<&str>, &[Action]) {
    match x {
        StepOrActions::Step(s) => (Some(s.narration.as_str()), s.actions.as_slice()),
        StepOrActions::Actions(a) => (None, a.as_slice()),
    }
}

/// One row of a Repair: the Action it replaces (`was`) and the one it proposes (`now`), in notation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepairRow {
    pub was: Option<String>,
    pub now: Option<String>,
}

/// Action-by-action comparison of a Repair. Unchanged rows have `was == now`.
pub fn repair_rows(before: &StepOrActions, after: &StepOrActions) -> Vec<RepairRow> {
    let a = repair_side(before).1;
    let b = repair_side(after).1;
    (0..a.len().max(b.len()))
        .map(|i| RepairRow { was: a.get(i).map(action_notation), now: b.get(i).map(action_notation) })
        .collect()
}

/// Appends Actions to a Step (the Setup when `step` is -1); a Plan with no Steps gets its first one. Taught
/// continuations merge into the Action before them.
pub fn append_actions(plan: &Plan, step: i32, actions: &[Action]) -> Plan {
    if actions.is_empty() {
        return plan.clone();
    }
    let Ok(step) = usize::try_from(step) else {
        let mut next = plan.clone();
        next.setup = Some(append_taught(plan.setup.as_deref().unwrap_or(&[]), actions));
        return next;
    };
    if plan.steps.is_empty() {
        let mut next = plan.clone();
        next.steps.push(Step { narration: String::new(), actions: append_taught(&[], actions) });
        return next;
    }
    let at = step.min(plan.steps.len() - 1);
    let current = plan.steps.get(at).map(|s| s.actions.as_slice()).unwrap_or(&[]);
    set_actions(plan, at as i32, append_taught(current, actions))
}

/// Which field of an Action a retarget changes: its selector, or a drag's drop target (`to`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetargetField {
    Selector,
    To,
}

/// Points an existing Action (its drop target when `field` is `To`) at a picked element. An Action without that
/// field, or an action index past the end, changes nothing.
pub fn retarget_action(
    plan: &Plan,
    step: i32,
    action: usize,
    field: RetargetField,
    selector: &str,
    fingerprint: Fingerprint,
) -> Plan {
    let list = actions_of(plan, step);
    let Some(a) = list.get(action) else {
        return plan.clone();
    };
    let mut next = a.clone();
    match (field, &mut next) {
        (RetargetField::To, Action::Drag { to, to_fingerprint, .. }) => {
            *to = selector.into();
            *to_fingerprint = Some(fingerprint);
        }
        (
            RetargetField::Selector,
            Action::Click { selector: s, fingerprint: f, .. }
            | Action::Hover { selector: s, fingerprint: f, .. }
            | Action::Highlight { selector: s, fingerprint: f, .. }
            | Action::Fill { selector: s, fingerprint: f, .. }
            | Action::Select { selector: s, fingerprint: f, .. }
            | Action::Drag { selector: s, fingerprint: f, .. },
        ) => {
            *s = selector.into();
            *f = Some(fingerprint);
        }
        // Press and Scroll only have a selector when they were given one (the TS checks `'selector' in a`).
        (
            RetargetField::Selector,
            Action::Press { selector: Some(s), fingerprint: f, .. }
            | Action::Scroll { selector: Some(s), fingerprint: f, .. },
        ) => {
            *s = selector.into();
            *f = Some(fingerprint);
        }
        _ => return plan.clone(),
    }
    set_actions(plan, step, replace_at(&list, action, next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2d_types::plan::Rect;

    fn fp(role: Option<&str>, name: Option<&str>, test_id: Option<&str>) -> Fingerprint {
        Fingerprint {
            role: role.map(Into::into),
            name: name.map(Into::into),
            text: None,
            test_id: test_id.map(Into::into),
            tag: "button".into(),
            rect: Rect::default(),
        }
    }

    fn click(selector: &str, fingerprint: Option<Fingerprint>) -> Action {
        Action::Click {
            selector: selector.into(),
            fingerprint,
            at: None,
            wait_for: None,
            modifiers: None,
            double: None,
        }
    }

    fn plan_with(steps: Vec<Vec<Action>>) -> Plan {
        Plan {
            version: 2,
            title: "t".into(),
            platform: None,
            start_path: "/".into(),
            setup: None,
            steps: steps.into_iter().map(|actions| Step { narration: String::new(), actions }).collect(),
        }
    }

    #[test]
    fn describes_named_element_by_its_fingerprint() {
        assert_eq!(describe_action(&click("#save", Some(fp(Some("button"), Some("Save"), None)))), "Click the \"Save\" button");
        assert_eq!(describe_action(&click("#save", Some(fp(None, Some("Save"), None)))), "Click \"Save\"");
    }

    #[test]
    fn describes_element_from_selector_when_no_name() {
        assert_eq!(describe_action(&click("text=\"Sign in\"", None)), "Click \"Sign in\"");
        assert_eq!(describe_action(&click("button >>> [data-testid=\"nav-main\"]", None)), "Click the nav main element");
        assert_eq!(describe_action(&click("#x", None)), "Click the element");
    }

    #[test]
    fn describes_scroll_and_wait() {
        let scroll_up = Action::Scroll { by: Some(-300.0), selector: None, fingerprint: None, at: None, wait_for: None };
        assert_eq!(describe_action(&scroll_up), "Scroll up the page");
        let wait = Action::Wait { seconds: Some(2.0), until: None, cut: Some(true) };
        assert_eq!(describe_action(&wait), "Wait 2 s, cut from the video");
        assert_eq!(action_notation(&wait), "Wait 2 s (cut)");
    }

    #[test]
    fn notation_lists_modifiers() {
        let held = Action::Click {
            selector: "a".into(),
            fingerprint: None,
            at: None,
            wait_for: None,
            modifiers: Some(vec![ClickModifier::ControlOrMeta, ClickModifier::Shift]),
            double: None,
        };
        assert_eq!(action_notation(&held), "Click a [Cmd/Ctrl+Shift]");
        assert_eq!(action_notation(&Action::Goto { path: "/x".into() }), "Go to /x");
    }

    #[test]
    fn change_kind_keeps_selector() {
        let next = change_kind(&click("#a", None), ActionKind::Hover);
        assert_eq!(next, Action::Hover { selector: "#a".into(), fingerprint: None, at: None, wait_for: None });
        assert_eq!(kind_of(&next), ActionKind::Hover);
        let wait_until = default_action(ActionKind::WaitUntil, "#m");
        assert_eq!(
            wait_until,
            Action::WaitUntil { until: WaitCondition::Visible, value: Some("#m".into()), timeout: None, cut: Some(true) }
        );
    }

    #[test]
    fn appends_to_setup_and_creates_first_step() {
        let empty = plan_with(vec![]);
        let with_setup = append_actions(&empty, -1, &[click("#login", None)]);
        assert_eq!(with_setup.setup, Some(vec![click("#login", None)]));
        assert!(with_setup.steps.is_empty());
        let first = append_actions(&empty, 0, &[click("#go", None)]);
        assert_eq!(first.steps.len(), 1);
        assert_eq!(first.steps[0].actions, vec![click("#go", None)]);
    }

    #[test]
    fn appends_past_the_last_step_into_the_last() {
        let p = plan_with(vec![vec![click("#a", None)]]);
        let next = append_actions(&p, 5, &[click("#b", None)]);
        assert_eq!(next.steps[0].actions, vec![click("#a", None), click("#b", None)]);
        assert_eq!(append_actions(&p, 0, &[]), p);
    }

    #[test]
    fn retargets_selector_and_drag_target() {
        let p = plan_with(vec![vec![click("#old", None)]]);
        let picked = fp(Some("button"), Some("New"), None);
        let next = retarget_action(&p, 0, 0, RetargetField::Selector, "#new", picked.clone());
        assert_eq!(next.steps[0].actions, vec![click("#new", Some(picked.clone()))]);

        let drag = Action::Drag {
            selector: "#card".into(),
            to: String::new(),
            to_fingerprint: None,
            to_at: None,
            fingerprint: None,
            at: None,
            wait_for: None,
        };
        let p = plan_with(vec![vec![drag]]);
        let next = retarget_action(&p, 0, 0, RetargetField::To, "#col", picked.clone());
        match &next.steps[0].actions[0] {
            Action::Drag { selector, to, to_fingerprint, .. } => {
                assert_eq!(selector, "#card");
                assert_eq!(to, "#col");
                assert_eq!(to_fingerprint, &Some(picked));
            }
            other => panic!("not a drag: {other:?}"),
        }
    }

    #[test]
    fn retarget_leaves_actions_without_the_field_alone() {
        let goto = Action::Goto { path: "/".into() };
        let p = plan_with(vec![vec![goto.clone()]]);
        let next = retarget_action(&p, 0, 0, RetargetField::Selector, "#x", fp(None, None, None));
        assert_eq!(next.steps[0].actions, vec![goto]);
        let next = retarget_action(&p, 0, 9, RetargetField::Selector, "#x", fp(None, None, None));
        assert_eq!(next, p);
    }

    #[test]
    fn repair_rows_pair_actions_by_index() {
        let before = StepOrActions::Actions(vec![click("#a", None), click("#b", None)]);
        let after = StepOrActions::Actions(vec![click("#a", None)]);
        let rows = repair_rows(&before, &after);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].was.as_deref(), Some("Click #a"));
        assert_eq!(rows[0].now.as_deref(), Some("Click #a"));
        assert_eq!(rows[1], RepairRow { was: Some("Click #b".into()), now: None });
    }

    #[test]
    fn step_edits_ignore_missing_steps() {
        let p = plan_with(vec![vec![], vec![]]);
        assert_eq!(add_step(&p).steps.len(), 3);
        assert_eq!(remove_step(&p, 0).steps.len(), 1);
        assert_eq!(remove_step(&p, -1), p);
        assert_eq!(set_narration(&p, 7, "x"), p);
        assert_eq!(set_narration(&p, 1, "x").steps[1].narration, "x");
        assert_eq!(set_actions(&p, -1, vec![]).setup, Some(vec![]));
        let p2 = plan_with(vec![vec![click("#a", None)], vec![click("#b", None)]]);
        let moved = move_step(&p2, 0, 1);
        assert_eq!(moved.steps[0].actions, vec![click("#b", None)]);
        assert_eq!(move_step(&p2, 1, 1), p2);
    }
}
