//! Port of `packages/studio/src/components/ActionFields.tsx`.
use std::rc::Rc;

use d2d_types::plan::{Action, ClickModifier, Fingerprint, WaitCondition};

use crate::components::fields::{check_box, number_field, select_field, text_field, text_field_dyn};
use crate::dom::E;
use crate::rt::Signal;
use crate::support::plan::{
    click_modifier_label, fingerprint_of, kind_of, wait_condition_label, ActionKind, RetargetField, CLICK_MODIFIERS,
};
use crate::ui::icon_data::Icon;
use crate::ui::icons::icon;

/// One Action as its fields see it. `get` reads it reactively (`None` once its row is gone), `put` writes the whole
/// Action back, `pick` asks the Live Page for an element, `locked` disables the controls.
#[derive(Clone)]
pub struct Row {
    pub get: Rc<dyn Fn() -> Option<Action>>,
    pub put: Rc<dyn Fn(Action)>,
    pub pick: Rc<dyn Fn(RetargetField)>,
    pub locked: Signal<bool>,
}

impl Row {
    /// Reads the Action. A removed row reads as `T::default()`; its scope is about to be disposed.
    fn with<T: Default>(&self, f: impl FnOnce(&Action) -> T) -> T {
        match (self.get)() {
            Some(a) => f(&a),
            None => T::default(),
        }
    }

    fn edit(&self, f: impl FnOnce(&mut Action)) {
        if let Some(mut a) = (self.get)() {
            f(&mut a);
            (self.put)(a);
        }
    }
}

const WAIT_CONDITIONS: [WaitCondition; 5] = [
    WaitCondition::Visible,
    WaitCondition::Hidden,
    WaitCondition::Text,
    WaitCondition::Url,
    WaitCondition::NetworkIdle,
];

/// `ActionFields`: the technical fields of one Action, appended to `panel`. Rebuilt only when the kind changes,
/// so typing keeps its focus and caret.
pub fn action_fields(panel: E, row: Row) -> E {
    let key = row.clone();
    panel.region(
        move || key.with(|a| Some(kind_of(a))),
        move |kind| match kind {
            Some(kind) => layout(&row, *kind),
            None => Vec::new(),
        },
    )
}

fn layout(row: &Row, kind: ActionKind) -> Vec<E> {
    match kind {
        ActionKind::Goto => vec![string_field(row, "Path", true, None, path_of, set_path)],
        ActionKind::Click => vec![selector_row(row), modifier_field(row), double_click(row)],
        ActionKind::Hover | ActionKind::Highlight => vec![selector_row(row)],
        ActionKind::Fill => vec![
            selector_row(row),
            string_field(row, "Value", false, None, value_of, set_value),
        ],
        ActionKind::Select => vec![
            selector_row(row),
            string_field(row, "Option", false, None, value_of, set_value),
        ],
        ActionKind::Press => vec![string_field(row, "Key", true, Some("Enter"), key_of, set_key)],
        ActionKind::Scroll => vec![scroll_row(row)],
        ActionKind::Drag => vec![selector_row(row), drop_row(row)],
        ActionKind::Wait => wait_layout(row),
        ActionKind::WaitUntil => wait_until_layout(row),
    }
}

/// A text field bound to one string of the Action.
fn string_field(
    row: &Row,
    label: &'static str,
    mono: bool,
    placeholder: Option<&'static str>,
    get: fn(&Action) -> String,
    set: fn(&mut Action, String),
) -> E {
    let (r, w) = (row.clone(), row.clone());
    text_field(
        label,
        move || r.with(|a| get(a)),
        move |v| w.edit(|a| set(a, v)),
        mono,
        row.locked.clone(),
        placeholder,
    )
}

/// Makes `e` hidden (inline `display: none`) while `show` is false.
pub fn shown(e: E, show: impl Fn() -> bool + 'static) -> E {
    e.bind_attr_with("style", move || (!show()).then(|| "display: none".to_string()))
}

fn selector_row(row: &Row) -> E {
    E::new("div")
        .class("selector-row")
        .child(string_field(row, "Selector", true, None, selector_of, set_selector))
        .child(pick_button(row, RetargetField::Selector))
        .child(fingerprint_line(row))
}

fn drop_row(row: &Row) -> E {
    E::new("div")
        .class("selector-row")
        .child(string_field(row, "Drop target", true, None, to_of, set_to))
        .child(pick_button(row, RetargetField::To))
}

fn scroll_row(row: &Row) -> E {
    let (by_get, by_put) = (row.clone(), row.clone());
    E::new("div")
        .class("selector-row")
        .child(string_field(
            row,
            "Selector (optional)",
            true,
            None,
            scroll_selector_of,
            set_scroll_selector,
        ))
        .child(pick_button(row, RetargetField::Selector))
        .child(number_field(
            "By (px)",
            move || by_get.with(by_of),
            move |v| by_put.edit(move |a| set_by(a, v)),
            row.locked.clone(),
            None,
            Some(50.0),
        ))
}

fn pick_button(row: &Row, field: RetargetField) -> E {
    let (pick, locked) = (row.pick.clone(), row.locked.clone());
    E::new("button")
        .attr("type", "button")
        .class("btn small")
        .bind_flag("disabled", move || locked.get())
        .on_click(move || (pick)(field))
        .child(icon(Icon::Crosshair, 16))
        .text(" Pick on page")
}

/// `FingerprintLine`: the element's Fingerprint, so the author can tell which element the selector means.
fn fingerprint_line(row: &Row) -> E {
    let (class_row, text_row) = (row.clone(), row.clone());
    E::new("p")
        .bind_class(move || {
            if class_row.with(|a| fingerprint_of(a).is_some()) {
                "fingerprint".to_string()
            } else {
                "fingerprint muted".to_string()
            }
        })
        .text_with(move || text_row.with(|a| fingerprint_text(a)))
}

fn fingerprint_text(a: &Action) -> String {
    match fingerprint_of(a) {
        Some(fp) => format!("Fingerprint: {}", fingerprint_label(fp)),
        None => "No Fingerprint yet. Pick the element on the page.".to_string(),
    }
}

/// `role "name" testid X <tag>`, skipping what the element does not have.
fn fingerprint_label(fp: &Fingerprint) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(role) = fp.role.as_deref().filter(|r| !r.is_empty()) {
        parts.push(role.to_string());
    }
    if let Some(name) = fp.name.as_ref().or(fp.text.as_ref()) {
        parts.push(format!("\"{name}\""));
    }
    if let Some(id) = &fp.test_id {
        parts.push(format!("testid {id}"));
    }
    parts.push(format!("<{}>", fp.tag));
    parts.join(" ")
}

fn modifier_field(row: &Row) -> E {
    let boxes = CLICK_MODIFIERS.into_iter().map(|m| {
        let (r, w) = (row.clone(), row.clone());
        let check = check_box(
            move || r.with(|a| click_modifier_held(a, m)),
            row.locked.clone(),
            move |on| w.edit(move |a| set_modifier(a, m, on)),
        );
        E::new("label")
            .class("check")
            .child(check)
            .child(E::new("span").text(click_modifier_label(m)))
    });
    E::new("div")
        .class("field pair")
        .attr("role", "group")
        .attr("aria-label", "Modifier keys held while clicking")
        .child(E::new("span").text("Modifiers"))
        .child(E::new("div").children(boxes))
}

fn double_click(row: &Row) -> E {
    let (r, w) = (row.clone(), row.clone());
    let check = check_box(
        move || r.with(|a| matches!(a, Action::Click { double: Some(true), .. })),
        row.locked.clone(),
        move |on| {
            w.edit(move |a| {
                if let Action::Click { double, .. } = a {
                    *double = on.then_some(true);
                }
            })
        },
    );
    E::new("label").class("check").child(check).text("Double-click")
}

fn wait_layout(row: &Row) -> Vec<E> {
    let (pause_get, pause_put) = (row.clone(), row.clone());
    let pause = select_field(
        "Pause",
        move || {
            if pause_get.with(is_narration) {
                "narration".to_string()
            } else {
                "seconds".to_string()
            }
        },
        &[
            ("seconds", "For a number of seconds"),
            ("narration", "Until the Narration ends"),
        ],
        row.locked.clone(),
        move |v: String| (pause_put.put)(pause_action(&v)),
    );
    let (sec_get, sec_put, sec_show) = (row.clone(), row.clone(), row.clone());
    let seconds = shown(
        number_field(
            "Seconds",
            move || sec_get.with(seconds_of),
            move |v| sec_put.edit(move |a| set_seconds(a, v)),
            row.locked.clone(),
            Some(0.0),
            Some(0.5),
        ),
        move || !sec_show.with(is_narration),
    );
    let cut_show = row.clone();
    vec![
        E::new("div").class("selector-row").child(pause).child(seconds),
        cut_field(row, move || !cut_show.with(is_narration)),
    ]
}

fn wait_until_layout(row: &Row) -> Vec<E> {
    let options: Vec<(&str, &str)> = WAIT_CONDITIONS
        .iter()
        .map(|c| (until_name(*c), wait_condition_label(*c)))
        .collect();
    let (until_get, until_put) = (row.clone(), row.clone());
    let until = select_field(
        "Until",
        move || until_get.with(until_of),
        &options,
        row.locked.clone(),
        move |v: String| until_put.edit(move |a| set_until(a, &v)),
    );
    let (timeout_get, timeout_put) = (row.clone(), row.clone());
    let timeout = number_field(
        "Give up after (s)",
        move || timeout_get.with(timeout_of),
        move |v| timeout_put.edit(move |a| set_timeout(a, v)),
        row.locked.clone(),
        Some(1.0),
        Some(5.0),
    );
    let (label_get, value_get, value_put, mono_get, place_get, value_show) = (
        row.clone(),
        row.clone(),
        row.clone(),
        row.clone(),
        row.clone(),
        row.clone(),
    );
    let value = shown(
        text_field_dyn(
            move || label_get.with(value_label_of),
            move || value_get.with(wait_value_of),
            move |v| value_put.edit(move |a| set_wait_value(a, v)),
            move || mono_get.with(|a| !matches!(a, Action::WaitUntil { until: WaitCondition::Text, .. })),
            row.locked.clone(),
            move || place_get.with(placeholder_of),
        ),
        move || value_show.with(|a| !matches!(a, Action::WaitUntil { until: WaitCondition::NetworkIdle, .. })),
    );
    vec![
        E::new("div").class("selector-row").child(until).child(timeout),
        value,
        cut_field(row, || true),
    ]
}

/// The "Cut the wait from the video" check box, shown when `show` holds.
fn cut_field(row: &Row, show: impl Fn() -> bool + 'static) -> E {
    let (r, w) = (row.clone(), row.clone());
    let check = check_box(
        move || r.with(cut_of),
        row.locked.clone(),
        move |on| w.edit(move |a| set_cut(a, on)),
    );
    shown(
        E::new("label")
            .class("check")
            .child(check)
            .text("Cut the wait from the video"),
        show,
    )
}

// Getters and setters, one pair per field. Each acts only on the variants that carry the field.

fn path_of(a: &Action) -> String {
    match a {
        Action::Goto { path } => path.clone(),
        _ => String::new(),
    }
}

fn set_path(a: &mut Action, v: String) {
    if let Action::Goto { path } = a {
        *path = v;
    }
}

fn selector_of(a: &Action) -> String {
    a.selector().unwrap_or("").to_string()
}

fn set_selector(a: &mut Action, v: String) {
    match a {
        Action::Click { selector, .. }
        | Action::Hover { selector, .. }
        | Action::Highlight { selector, .. }
        | Action::Fill { selector, .. }
        | Action::Select { selector, .. }
        | Action::Drag { selector, .. } => *selector = v,
        _ => {}
    }
}

fn scroll_selector_of(a: &Action) -> String {
    match a {
        Action::Scroll { selector, .. } => selector.clone().unwrap_or_default(),
        _ => String::new(),
    }
}

/// An emptied selector means "no selector", as the TypeScript does.
fn set_scroll_selector(a: &mut Action, v: String) {
    if let Action::Scroll { selector, .. } = a {
        *selector = (!v.is_empty()).then_some(v);
    }
}

fn by_of(a: &Action) -> Option<f64> {
    match a {
        Action::Scroll { by, .. } => *by,
        _ => None,
    }
}

fn set_by(a: &mut Action, v: Option<f64>) {
    if let Action::Scroll { by, .. } = a {
        *by = v;
    }
}

fn to_of(a: &Action) -> String {
    match a {
        Action::Drag { to, .. } => to.clone(),
        _ => String::new(),
    }
}

fn set_to(a: &mut Action, v: String) {
    if let Action::Drag { to, .. } = a {
        *to = v;
    }
}

fn value_of(a: &Action) -> String {
    match a {
        Action::Fill { value, .. } | Action::Select { value, .. } => value.clone(),
        _ => String::new(),
    }
}

fn set_value(a: &mut Action, v: String) {
    match a {
        Action::Fill { value, .. } | Action::Select { value, .. } => *value = v,
        _ => {}
    }
}

fn key_of(a: &Action) -> String {
    match a {
        Action::Press { key, .. } => key.clone(),
        _ => String::new(),
    }
}

fn set_key(a: &mut Action, v: String) {
    if let Action::Press { key, .. } = a {
        *key = v;
    }
}

fn click_modifier_held(a: &Action, m: ClickModifier) -> bool {
    matches!(a, Action::Click { modifiers: Some(list), .. } if list.contains(&m))
}

/// Keeps the order the boxes were ticked in, and drops the field when none is held (`modifiers.length ? … : undefined`).
fn set_modifier(a: &mut Action, m: ClickModifier, on: bool) {
    if let Action::Click { modifiers, .. } = a {
        let mut list = modifiers.take().unwrap_or_default();
        list.retain(|x| *x != m);
        if on {
            list.push(m);
        }
        *modifiers = (!list.is_empty()).then_some(list);
    }
}

fn is_narration(a: &Action) -> bool {
    matches!(a, Action::Wait { until: Some(u), .. } if u.as_str() == "narration")
}

/// Choosing the pause kind replaces the whole wait, as the TypeScript does.
fn pause_action(v: &str) -> Action {
    if v == "narration" {
        Action::Wait {
            seconds: None,
            until: Some("narration".to_string()),
            cut: None,
        }
    } else {
        Action::Wait {
            seconds: Some(1.0),
            until: None,
            cut: None,
        }
    }
}

fn seconds_of(a: &Action) -> Option<f64> {
    match a {
        Action::Wait { seconds, .. } => *seconds,
        _ => None,
    }
}

fn set_seconds(a: &mut Action, v: Option<f64>) {
    if let Action::Wait { seconds, until, .. } = a {
        *seconds = v;
        *until = None;
    }
}

fn cut_of(a: &Action) -> bool {
    matches!(
        a,
        Action::Wait { cut: Some(true), .. } | Action::WaitUntil { cut: Some(true), .. }
    )
}

fn set_cut(a: &mut Action, on: bool) {
    match a {
        Action::Wait { cut, .. } | Action::WaitUntil { cut, .. } => *cut = on.then_some(true),
        _ => {}
    }
}

fn until_name(c: WaitCondition) -> &'static str {
    match c {
        WaitCondition::Visible => "visible",
        WaitCondition::Hidden => "hidden",
        WaitCondition::Text => "text",
        WaitCondition::Url => "url",
        WaitCondition::NetworkIdle => "network-idle",
    }
}

fn until_from(name: &str) -> Option<WaitCondition> {
    WAIT_CONDITIONS.into_iter().find(|c| until_name(*c) == name)
}

fn until_of(a: &Action) -> String {
    match a {
        Action::WaitUntil { until, .. } => until_name(*until).to_string(),
        _ => String::new(),
    }
}

/// Switching to network idle drops the value; switching to any other condition keeps one, empty if none.
fn set_until(a: &mut Action, name: &str) {
    if let Action::WaitUntil { until, value, .. } = a {
        let Some(c) = until_from(name) else {
            return;
        };
        *until = c;
        if c == WaitCondition::NetworkIdle {
            *value = None;
        } else {
            value.get_or_insert_with(String::new);
        }
    }
}

fn timeout_of(a: &Action) -> Option<f64> {
    match a {
        Action::WaitUntil { timeout, .. } => *timeout,
        _ => None,
    }
}

fn set_timeout(a: &mut Action, v: Option<f64>) {
    if let Action::WaitUntil { timeout, .. } = a {
        *timeout = v;
    }
}

fn value_label_of(a: &Action) -> String {
    let label = match a {
        Action::WaitUntil {
            until: WaitCondition::Text,
            ..
        } => "Text",
        Action::WaitUntil {
            until: WaitCondition::Url,
            ..
        } => "URL part",
        _ => "Selector",
    };
    label.to_string()
}

fn placeholder_of(a: &Action) -> Option<String> {
    let text = match a {
        Action::WaitUntil {
            until: WaitCondition::Text,
            ..
        } => "Report ready",
        Action::WaitUntil {
            until: WaitCondition::Url,
            ..
        } => "/reports/",
        _ => "[data-testid=results]",
    };
    Some(text.to_string())
}

fn wait_value_of(a: &Action) -> String {
    match a {
        Action::WaitUntil { value, .. } => value.clone().unwrap_or_default(),
        _ => String::new(),
    }
}

fn set_wait_value(a: &mut Action, v: String) {
    if let Action::WaitUntil { value, .. } = a {
        *value = Some(v);
    }
}
