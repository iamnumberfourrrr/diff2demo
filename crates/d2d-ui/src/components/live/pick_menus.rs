//! Port of `packages/studio/src/components/live/PickMenus.tsx`: the verb menu at a picked element, the dropdown
//! options menu, "Type into it…" and the "Use this element?" panel with its Advanced selectors. The TS used ui-sdk's
//! top-layer menus; here the menus sit in the frame under the element, and handle their own keys (arrows, Enter,
//! ArrowRight, Escape) and dismissal (a press outside them).

use std::iter;
use std::rc::Rc;

use d2d_api::live::{LiveOption, LiveTarget, PickVerb, TargetKind};
use d2d_api::Rect;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, Event, HtmlElement, KeyboardEvent, Node};

use super::surface::below_style;
use crate::dom::E;
use crate::rt::{effect, Signal};
use crate::support::popover::Popover;
use crate::ui::icons::{icon, Icon};

/// No row is highlighted.
const NONE: usize = usize::MAX;

/// Where the submenu of the verb menu opens: beside its trigger, with the menu's padding as the gap.
const SUB_OPEN: &str = "position:absolute;left:100%;top:0;margin-left:4px;z-index:3";

/// The verbs the menu offers, in its order, with the label the author reads.
const VERBS: [(PickVerb, &str); 5] = [
    (PickVerb::Click, "Click it"),
    (PickVerb::Fill, "Type into it…"),
    (PickVerb::Highlight, "Highlight it"),
    (PickVerb::Hover, "Point at it"),
    (PickVerb::Drag, "Drag it to…"),
];

/// Whether the verb menu offers `verb` for an element of `kind`: typing needs a text field, dragging a plain element.
fn offers(verb: &PickVerb, kind: &TargetKind) -> bool {
    match verb {
        PickVerb::Fill => matches!(kind, TargetKind::Text),
        PickVerb::Drag => matches!(kind, TargetKind::Other),
        _ => true,
    }
}

/// The option's label, or its value when the page gives it no label (the TS `o.label || o.value`).
fn option_label(o: &LiveOption) -> String {
    if o.label.is_empty() {
        o.value.clone()
    } else {
        o.label.clone()
    }
}

/// One row of a menu: a choice, or a submenu of choices that opens beside it. A menu holds at most one submenu.
enum Row<T> {
    Item(String, T),
    Sub(String, Vec<(String, T)>),
}

/// Highlight and submenu state of one menu. Shared by the menu's rows and its keys.
#[derive(Clone)]
struct Nav {
    hi: Signal<usize>,
    sub_open: Signal<bool>,
    sub_hi: Signal<usize>,
}

impl Nav {
    fn new() -> Nav {
        Nav {
            hi: Signal::new(NONE),
            sub_open: Signal::new(false),
            sub_hi: Signal::new(NONE),
        }
    }
}

/// Where the highlight moves for `key` in a list of `n` rows, or `None` when `key` does not move it.
fn step(hi: usize, n: usize, key: &str) -> Option<usize> {
    if n == 0 {
        return None;
    }
    match key {
        "ArrowDown" => Some(if hi == NONE || hi + 1 >= n { 0 } else { hi + 1 }),
        "ArrowUp" => Some(if hi == NONE || hi == 0 { n - 1 } else { hi - 1 }),
        "Home" => Some(0),
        "End" => Some(n - 1),
        _ => None,
    }
}

fn key_of(ev: &Event) -> String {
    ev.dyn_ref::<KeyboardEvent>().map(|k| k.key()).unwrap_or_default()
}

/// The menu's keys. They stop at the menu, so the Live Page's key forwarding never sees them. Escape closes the
/// submenu first, then the menu.
fn menu_key<T: Clone + 'static>(ev: &Event, nav: &Nav, rows: &[Row<T>], pick: &dyn Fn(T), close: &dyn Fn()) {
    ev.stop_propagation();
    let key = key_of(ev);
    let sub = rows.iter().find_map(|r| match r {
        Row::Sub(_, subs) => Some(subs),
        Row::Item(..) => None,
    });
    if key == "Escape" {
        if nav.sub_open.get_untracked() {
            nav.sub_open.set(false);
        } else {
            close();
        }
        return;
    }
    if let (true, Some(subs)) = (nav.sub_open.get_untracked(), sub) {
        let at = nav.sub_hi.get_untracked();
        match key.as_str() {
            "ArrowLeft" => nav.sub_open.set(false),
            "Enter" => {
                if let Some((_, value)) = subs.get(at) {
                    pick(value.clone());
                }
            }
            k => {
                if let Some(n) = step(at, subs.len(), k) {
                    nav.sub_hi.set(n);
                }
            }
        }
        return;
    }
    let at = nav.hi.get_untracked();
    match key.as_str() {
        "Enter" | " " => match rows.get(at) {
            Some(Row::Item(_, value)) => pick(value.clone()),
            Some(Row::Sub(..)) => open_sub(nav),
            None => {}
        },
        "ArrowRight" if matches!(rows.get(at), Some(Row::Sub(..))) => open_sub(nav),
        k => {
            if let Some(n) = step(at, rows.len(), k) {
                nav.hi.set(n);
            }
        }
    }
}

fn open_sub(nav: &Nav) {
    nav.sub_hi.set(NONE);
    nav.sub_open.set(true);
}

/// One choice. Hovering highlights it; a click or Enter picks it.
fn item<T: Clone + 'static>(label: &str, hi: Signal<usize>, at: usize, value: T, pick: Rc<dyn Fn(T)>) -> E {
    let highlight = hi.clone();
    E::new("div")
        .class("menu-item")
        .attr("role", "menuitem")
        .bind_flag("data-highlighted", move || hi.get() == at)
        .on("pointerenter", move |_| highlight.set(at))
        .on_click(move || pick(value.clone()))
        .text(label)
}

/// A submenu: its trigger row, and the panel of choices that opens beside it while the pointer or highlight is there.
fn sub_row<T: Clone + 'static>(label: &str, subs: &[(String, T)], nav: &Nav, at: usize, pick: Rc<dyn Fn(T)>) -> E {
    let open = nav.sub_open.clone();
    let open_on_enter = nav.sub_open.clone();
    let open_on_leave = nav.sub_open.clone();
    let hi = nav.hi.clone();
    let trigger = E::new("div")
        .class("menu-item")
        .attr("role", "menuitem")
        .attr("aria-haspopup", "menu")
        .bind_flag("data-highlighted", {
            let hi = hi.clone();
            move || hi.get() == at
        })
        .on("pointerenter", move |_| {
            hi.set(at);
            open_on_enter.set(true);
        })
        .text(label)
        .child(icon(Icon::ChevronRight, 14));
    let panel = E::new("div")
        .class("menu live-menu")
        .attr("role", "menu")
        .bind_attr_with("style", move || {
            Some(if open.get() { SUB_OPEN.to_string() } else { "display:none".to_string() })
        })
        .children(subs.iter().enumerate().map(|(j, (l, v))| {
            item(l, nav.sub_hi.clone(), j, v.clone(), pick.clone())
        }));
    E::new("div")
        .attr("style", "position:relative")
        .on("pointerleave", move |_| open_on_leave.set(false))
        .child(trigger)
        .child(panel)
}

/// A menu of rows (under an optional group label) that handles its own keys, and focuses itself so they arrive.
fn panel<T: Clone + 'static>(group: Option<&str>, rows: Vec<Row<T>>, pick: Rc<dyn Fn(T)>, close: Rc<dyn Fn()>) -> E {
    let nav = Nav::new();
    let rows = Rc::new(rows);
    let keys = {
        let (nav, rows, pick, close) = (nav.clone(), rows.clone(), pick.clone(), close.clone());
        move |ev: Event| menu_key(&ev, &nav, &rows, &*pick, &*close)
    };
    let items = rows.iter().enumerate().map(|(at, row)| match row {
        Row::Item(label, value) => item(label, nav.hi.clone(), at, value.clone(), pick.clone()),
        Row::Sub(label, subs) => sub_row(label, subs, &nav, at, pick.clone()),
    });
    let menu = E::new("div")
        .class("menu live-menu")
        .attr("role", "menu")
        .attr("tabindex", "-1")
        .on("keydown", keys);
    let menu = match group {
        Some(label) => menu.child(
            E::new("div")
                .attr("role", "group")
                .child(E::new("div").class("menu-label").text(label)),
        ),
        None => menu,
    };
    let menu = menu.children(items);
    focus_later(menu.el().clone());
    menu
}

/// Focuses `node` once it is in the document (the caller inserts it synchronously, so the next task sees it).
fn focus_later(el: Element) {
    spawn_local(async move {
        if let Some(el) = el.dyn_ref::<HtmlElement>() {
            let _ = el.focus();
        }
    });
}

/// Places `child` under the picked element `rect`, in the frame (the TS `anchor` plus `sideOffset`: `live-panel-at`'s
/// padding is the gap).
pub fn anchored(rect: Rect, vp: (f64, f64), child: E) -> E {
    E::new("div").class("live-panel-at").attr("style", &below_style(rect, vp)).child(child)
}

/// A menu anchored under `rect`. A press outside it, or Escape while it has focus, reports through `on_close`.
fn menu_at(rect: Rect, vp: (f64, f64), menu: E, on_close: Rc<dyn Fn()>) -> E {
    let wrapper = anchored(rect, vp, menu);
    let pop = Popover::new();
    pop.set_root(wrapper.el().unchecked_ref::<Node>());
    pop.set_open(true);
    effect(move || {
        if !pop.is_open() {
            on_close();
        }
    });
    wrapper
}

/// The verb menu at a picked element: what the author can do with it. A dropdown adds its options as a submenu.
/// `on_verb` gets the verb and, for a dropdown option, its value (the TS verb `select`).
pub fn pick_menu(
    target: &LiveTarget,
    vp: (f64, f64),
    on_verb: impl Fn(PickVerb, Option<String>) + 'static,
    on_close: impl Fn() + 'static,
) -> E {
    let mut rows: Vec<Row<(PickVerb, Option<String>)>> = VERBS
        .iter()
        .filter(|(verb, _)| offers(verb, &target.kind))
        .map(|(verb, label)| Row::Item(label.to_string(), (verb.clone(), None)))
        .collect();
    if matches!(target.kind, TargetKind::Select) {
        let subs = target
            .options
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|o| (option_label(o), (PickVerb::Select, Some(o.value.clone()))))
            .collect();
        rows.push(Row::Sub("Choose an option".to_string(), subs));
    }
    let pick: Rc<dyn Fn((PickVerb, Option<String>))> = Rc::new(move |(verb, value)| on_verb(verb, value));
    let on_close: Rc<dyn Fn()> = Rc::new(on_close);
    let menu = panel(Some(target.label.as_str()), rows, pick, on_close.clone());
    menu_at(target.rect, vp, menu, on_close)
}

/// The dropdown options of a `select` the author chose to act on: picking one hands its value to `on_choose`.
pub fn choose_menu(
    rect: Rect,
    vp: (f64, f64),
    options: &[LiveOption],
    on_choose: impl Fn(String) + 'static,
    on_close: impl Fn() + 'static,
) -> E {
    let rows = options
        .iter()
        .map(|o| Row::Item(option_label(o), o.value.clone()))
        .collect();
    let pick: Rc<dyn Fn(String)> = Rc::new(on_choose);
    let on_close: Rc<dyn Fn()> = Rc::new(on_close);
    let menu = panel(None, rows, pick, on_close.clone());
    menu_at(rect, vp, menu, on_close)
}

/// The "Type into it…" form. Enter (or "Add to the Step") sends the text to `on_submit`; Escape and "Cancel" call
/// `on_cancel`. Keys and presses stop here, so the Live Page never sees them.
pub fn type_into_form(target: &LiveTarget, on_submit: impl Fn(String) + 'static, on_cancel: impl Fn() + 'static) -> E {
    let value = Signal::new(String::new());
    let on_cancel: Rc<dyn Fn()> = Rc::new(on_cancel);
    let on_submit = Rc::new(on_submit);
    let input = E::new("input")
        .class("input")
        .attr("placeholder", "What to type")
        .bind_value(value.clone());
    focus_later(input.el().clone());
    let keys = {
        let cancel = on_cancel.clone();
        move |ev: Event| {
            ev.stop_propagation();
            if key_of(&ev) == "Escape" {
                cancel();
            }
        }
    };
    let submit = {
        let on_submit = on_submit.clone();
        let value = value.clone();
        move || on_submit(value.get_untracked())
    };
    let cancel = on_cancel.clone();
    E::new("form")
        .class("live-panel")
        .on("keydown", keys)
        .on("pointerdown", |ev: Event| ev.stop_propagation())
        .on_submit(submit)
        .child(
            E::new("label")
                .class("field")
                .child(E::new("span").text(&format!("Type into {}", target.label)))
                .child(input),
        )
        .child(
            E::new("div")
                .class("live-panel-actions")
                .child(
                    E::new("button")
                        .attr("type", "submit")
                        .class("btn primary small")
                        .text("Add to the Step"),
                )
                .child(
                    E::new("button")
                        .attr("type", "button")
                        .class("btn small")
                        .text("Cancel")
                        .on_click(move || cancel()),
                ),
        )
}

/// "Use this element?": the element a Step's Action should use, chosen among the selector the page gives and its
/// alternatives. `on_apply` gets the chosen selector; "Cancel" calls `on_cancel`.
pub fn retarget_panel(target: &LiveTarget, on_apply: impl Fn(String) + 'static, on_cancel: impl Fn() + 'static) -> E {
    let mut options: Vec<String> = Vec::new();
    for s in iter::once(&target.selector).chain(target.alternatives.iter()) {
        if !options.contains(s) {
            options.push(s.clone());
        }
    }
    let chosen = Signal::new(target.selector.clone());
    let advanced = Signal::new(false);
    let apply = Rc::new(on_apply);
    let cancel = Rc::new(on_cancel);
    let radios = options.iter().map(|s| {
        let pick = chosen.clone();
        let value = s.clone();
        E::new("label")
            .class("picker-option")
            .child(
                E::new("input")
                    .attr("type", "radio")
                    .attr("name", "retarget-selector")
                    .attr("value", s)
                    .flag("checked", *s == target.selector)
                    .on("change", move |_| pick.set(value.clone())),
            )
            .child(E::new("code").text(s))
    });
    let toggle = advanced.clone();
    let body = advanced.clone();
    let cancel_btn = cancel.clone();
    let apply_btn = apply.clone();
    let chosen_btn = chosen.clone();
    E::new("div")
        .class("live-panel")
        .on("pointerdown", |ev: Event| ev.stop_propagation())
        .on("keydown", |ev: Event| ev.stop_propagation())
        .child(E::new("p").class("live-panel-title").text(&format!("Use {}?", target.label)))
        .child(
            E::new("div")
                .class("advanced")
                .child(
                    E::new("button")
                        .attr("type", "button")
                        .class("link-btn")
                        .text("Advanced: how filming finds it")
                        .on_click(move || toggle.set(!toggle.get_untracked())),
                )
                .child(
                    E::new("div")
                        .class("advanced-body")
                        .bind_flag("hidden", move || !body.get())
                        .child(
                            E::new("fieldset")
                                .class("picker-options")
                                .child(E::new("legend").text("Selector"))
                                .children(radios),
                        ),
                ),
        )
        .child(
            E::new("div")
                .class("live-panel-actions")
                .child(
                    E::new("button")
                        .attr("type", "button")
                        .class("btn primary small")
                        .text("Use this element")
                        .on_click(move || apply_btn(chosen_btn.get_untracked())),
                )
                .child(
                    E::new("button")
                        .attr("type", "button")
                        .class("btn small")
                        .text("Cancel")
                        .on_click(move || cancel_btn()),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::{step, NONE};

    #[test]
    fn arrows_wrap_and_home_end_jump() {
        assert_eq!(step(NONE, 3, "ArrowDown"), Some(0));
        assert_eq!(step(NONE, 3, "ArrowUp"), Some(2));
        assert_eq!(step(0, 3, "ArrowDown"), Some(1));
        assert_eq!(step(2, 3, "ArrowDown"), Some(0));
        assert_eq!(step(0, 3, "ArrowUp"), Some(2));
        assert_eq!(step(1, 3, "Home"), Some(0));
        assert_eq!(step(0, 3, "End"), Some(2));
    }

    #[test]
    fn empty_menus_and_other_keys_do_nothing() {
        assert_eq!(step(NONE, 0, "ArrowDown"), None);
        assert_eq!(step(0, 3, "Enter"), None);
    }
}
