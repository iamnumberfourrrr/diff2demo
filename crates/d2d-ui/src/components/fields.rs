//! Port of `packages/studio/src/components/Fields.tsx`: labelled text, number and select fields, and check boxes.
//! Each control's value is read through a getter and every edit goes to a callback, so the Step pane can rebuild
//! nothing while a field is typed in (the caret stays put, as it does under React's controlled inputs).

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlInputElement, HtmlSelectElement, HtmlTextAreaElement};

use crate::dom::E;
use crate::rt::{effect, Signal};

/// `TextField`: a `label.field` wrapping a text input (`mono` picks the monospace class).
pub fn text_field(
    label: &'static str,
    value: impl Fn() -> String + 'static,
    on_input: impl Fn(String) + 'static,
    mono: bool,
    disabled: Signal<bool>,
    placeholder: Option<&'static str>,
) -> E {
    text_field_dyn(
        move || label.to_owned(),
        value,
        on_input,
        move || mono,
        disabled,
        move || placeholder.map(str::to_owned),
    )
}

/// `TextField` whose caption, monospace flag and placeholder follow signals (the waitUntil value box changes with its condition).
pub fn text_field_dyn(
    label: impl Fn() -> String + 'static,
    value: impl Fn() -> String + 'static,
    on_input: impl Fn(String) + 'static,
    mono: impl Fn() -> bool + 'static,
    disabled: Signal<bool>,
    placeholder: impl Fn() -> Option<String> + 'static,
) -> E {
    let input = E::new("input")
        .bind_class(move || if mono() { "input mono".to_owned() } else { "input".to_owned() })
        .attr("spellcheck", "false")
        .bind_flag("disabled", move || disabled.get())
        .bind_attr_with("placeholder", placeholder);
    E::new("label")
        .class("field")
        .child(E::new("span").text_with(label))
        .child(bind_control(input, value, on_input))
}

/// `NumberField`: an empty box reads as `None`, and so does any value that is not a finite number.
pub fn number_field(
    label: &str,
    value: impl Fn() -> Option<f64> + 'static,
    on_input: impl Fn(Option<f64>) + 'static,
    disabled: Signal<bool>,
    min: Option<f64>,
    step: Option<f64>,
) -> E {
    let mut input = E::new("input")
        .class("input")
        .attr("type", "number")
        .attr("inputmode", "decimal")
        .bind_flag("disabled", move || disabled.get());
    if let Some(m) = min {
        input = input.attr("min", &m.to_string());
    }
    if let Some(s) = step {
        input = input.attr("step", &s.to_string());
    }
    let control = bind_control(
        input,
        move || value().map(|n| n.to_string()).unwrap_or_default(),
        move |text| on_input(text.parse::<f64>().ok().filter(|n| n.is_finite())),
    );
    field(label, control)
}

/// A `label.field` with a `select` of `(value, text)` options, bound like the text field.
pub fn select_field(
    label: &str,
    value: impl Fn() -> String + 'static,
    options: &[(&str, &str)],
    disabled: Signal<bool>,
    on_input: impl Fn(String) + 'static,
) -> E {
    let select = E::new("select")
        .class("select")
        .bind_flag("disabled", move || disabled.get())
        .children(options.iter().map(|(v, text)| E::new("option").attr("value", v).text(text)));
    field(label, bind_control(select, value, on_input))
}

/// A check box, bound to `checked()` and reporting each toggle to `on_change`. The caller wraps it in `label.check`.
pub fn check_box(
    checked: impl Fn() -> bool + 'static,
    disabled: Signal<bool>,
    on_change: impl Fn(bool) + 'static,
) -> E {
    let input = E::new("input")
        .attr("type", "checkbox")
        .bind_flag("disabled", move || disabled.get());
    let el = input.el().clone();
    let read = el.clone();
    effect(move || {
        let next = checked();
        if let Some(i) = read.dyn_ref::<HtmlInputElement>() {
            if i.checked() != next {
                i.set_checked(next);
            }
        }
    });
    input.on("change", move |_| {
        if let Some(i) = el.dyn_ref::<HtmlInputElement>() {
            on_change(i.checked());
        }
    })
}

/// Keeps a form control's value equal to `value()` and reports each typed value to `on_input`.
/// The control is only rewritten when it differs, so the caret does not jump while typing.
pub fn bind_control(
    control: E,
    value: impl Fn() -> String + 'static,
    on_input: impl Fn(String) + 'static,
) -> E {
    let el = control.el().clone();
    let read = el.clone();
    effect(move || {
        let next = value();
        if control_value(&read).as_deref() != Some(next.as_str()) {
            set_control_value(&read, &next);
        }
    });
    control.on("input", move |_| {
        if let Some(v) = control_value(&el) {
            on_input(v);
        }
    })
}

/// `label.field` holding a caption `span` and the control, as the TS markup nests them.
pub fn field(label: &str, control: E) -> E {
    E::new("label").class("field").child(E::new("span").text(label)).child(control)
}

fn control_value(el: &Element) -> Option<String> {
    if let Some(i) = el.dyn_ref::<HtmlInputElement>() {
        Some(i.value())
    } else if let Some(t) = el.dyn_ref::<HtmlTextAreaElement>() {
        Some(t.value())
    } else {
        el.dyn_ref::<HtmlSelectElement>().map(|s| s.value())
    }
}

fn set_control_value(el: &Element, value: &str) {
    if let Some(i) = el.dyn_ref::<HtmlInputElement>() {
        i.set_value(value);
    } else if let Some(t) = el.dyn_ref::<HtmlTextAreaElement>() {
        t.set_value(value);
    } else if let Some(s) = el.dyn_ref::<HtmlSelectElement>() {
        s.set_value(value);
    }
}
