//! Port of `packages/studio/src/components/live/LiveToolbar.tsx`: the address bar, Back, Forward and Reload, Pick,
//! Teach, Next Step and Replay. ui-sdk's Toolbar and Toggle become a `role="toolbar"` with arrow-key focus and a
//! pressed button, which is what the copied CSS keys on (`data-pressed`, `aria-disabled`).

use std::rc::Rc;

use d2d_api::live::LiveState;
use d2d_api::LivePageView;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, HtmlElement, KeyboardEvent};

use crate::dom::E;
use crate::rt::{effect, Signal};
use crate::ui::icons::{icon, Icon};

/// The Live Page toolbar. `blocked` says why Pick, Teach, Next Step and Replay cannot be used right now.
#[derive(Clone)]
pub struct Toolbar {
    pub live: Signal<Option<LivePageView>>,
    /// "Step 3" or "Setup": where Pick and Teach write.
    pub step_label: Signal<String>,
    pub picking: Signal<bool>,
    pub teaching: Signal<bool>,
    pub blocked: Signal<Option<String>>,
    pub on_navigate: Rc<dyn Fn(&str)>,
    pub on_pick: Rc<dyn Fn(bool)>,
    pub on_teach: Rc<dyn Fn(bool)>,
    pub on_next_step: Rc<dyn Fn()>,
    pub on_replay: Rc<dyn Fn()>,
}

fn gate(f: impl Fn() -> bool + 'static) -> Rc<dyn Fn() -> bool> {
    Rc::new(f)
}

/// A toolbar button. Disabled means `aria-disabled` (the button stays in arrow-key order) and clicks do nothing.
fn control(class: &'static str, enabled: Rc<dyn Fn() -> bool>, act: impl Fn() + 'static) -> E {
    let gated = enabled.clone();
    E::new("button")
        .class(class)
        .bind_attr_with("aria-disabled", move || (!enabled()).then(|| "true".to_string()))
        .on_click(move || {
            if gated() {
                act();
            }
        })
}

/// A pressed-state button: `data-pressed` while on, and a click asks for the opposite.
fn toggle(
    class: &'static str,
    pressed: Signal<bool>,
    enabled: Rc<dyn Fn() -> bool>,
    title: impl Fn() -> String + 'static,
    change: Rc<dyn Fn(bool)>,
) -> E {
    let (on, flag, aria) = (pressed.clone(), pressed.clone(), pressed);
    control(class, enabled, move || change(!on.get()))
        .bind_attr_with("aria-pressed", move || Some(if aria.get() { "true" } else { "false" }.to_string()))
        .bind_flag("data-pressed", move || flag.get())
        .bind_attr_with("title", move || Some(title()))
}

fn focus(el: &Element) {
    if let Ok(el) = el.clone().dyn_into::<HtmlElement>() {
        let _ = el.focus();
    }
}

/// Moves focus to the next (`dir` = 1) or previous (-1) item of the toolbar: a button or the address field. Disabled
/// items and separators are skipped (the ui-sdk Toolbar's roving focus, ADR 0010).
fn step_focus(bar: &Element, from: &Element, dir: i32) {
    let mut item = from.clone();
    while let Some(parent) = item.parent_element() {
        if &parent == bar {
            break;
        }
        item = parent;
    }
    let mut cur = item;
    loop {
        let next = if dir > 0 { cur.next_element_sibling() } else { cur.previous_element_sibling() };
        let Some(next) = next else { return };
        cur = next;
        let target = match cur.tag_name().as_str() {
            "BUTTON" => Some(cur.clone()),
            "FORM" => cur.query_selector("input").ok().flatten(),
            _ => None,
        };
        let Some(target) = target else { continue };
        if target.get_attribute("aria-disabled").as_deref() == Some("true") || target.has_attribute("disabled") {
            continue;
        }
        focus(&target);
        return;
    }
}

impl Toolbar {
    fn browsing(&self) -> bool {
        self.live.with(|l| matches!(l.as_ref().map(|v| &v.state), Some(LiveState::Live)))
    }

    /// Pick, Teach, Next Step and Replay work: the Live Page browses and nothing blocks writing.
    fn writing(&self) -> bool {
        self.browsing() && self.blocked.with(Option::is_none)
    }

    /// The reason a control is blocked, else `fallback` (TS `blocked ?? …`).
    fn title(&self, fallback: String) -> String {
        self.blocked.with(|b| b.clone().unwrap_or(fallback))
    }

    pub fn build(&self) -> E {
        let address = Signal::new(String::new());
        let editing = Signal::new(false);
        {
            let (live, address, editing) = (self.live.clone(), address.clone(), editing.clone());
            effect(move || {
                let url = live.with(|l| l.as_ref().map(|v| v.url.clone()));
                if let (Some(url), false) = (url, editing.get()) {
                    address.set(url);
                }
            });
        }

        let browsing = {
            let b = self.clone();
            gate(move || b.browsing())
        };
        let writing = {
            let b = self.clone();
            gate(move || b.writing())
        };

        let submit = {
            let (address, editing, nav) = (address.clone(), editing.clone(), self.on_navigate.clone());
            move || {
                let to = address.get().trim().to_string();
                editing.set(false);
                if !to.is_empty() {
                    nav(&to);
                }
            }
        };
        let input = E::new("input")
            .class("input mono")
            .attr("aria-label", "Address of the Live Page")
            .attr("spellcheck", "false")
            .bind_flag("disabled", {
                let browsing = browsing.clone();
                move || !browsing()
            })
            .bind_value(address)
            .on("focus", {
                let editing = editing.clone();
                move |_: Event| editing.set(true)
            })
            .on("blur", move |_: Event| editing.set(false));
        let form = E::new("form").class("live-address").on_submit(submit).child(input);

        let pick = {
            let b = self.clone();
            toggle(
                "btn small live-toggle",
                self.picking.clone(),
                writing.clone(),
                move || b.title(format!("Click an element on the page to add an Action to {}", b.step_label.get())),
                self.on_pick.clone(),
            )
            .child(icon(Icon::Crosshair, 16))
            .text(" ")
            .child(E::new("span").class("live-btn-text").text("Pick"))
        };

        let teach = {
            let enabled = {
                let (w, t) = (writing.clone(), self.teaching.clone());
                gate(move || w() || t.get())
            };
            let (bt, bl, teaching) = (self.clone(), self.clone(), self.teaching.clone());
            toggle(
                "btn small live-toggle teach",
                self.teaching.clone(),
                enabled,
                move || bt.title(format!("What you do on the page is written into {}", bt.step_label.get())),
                self.on_teach.clone(),
            )
            .child(icon(Icon::GraduationCap, 16))
            .text(" ")
            .child(E::new("span").class("live-btn-text").text_with(move || {
                if teaching.get() {
                    format!("Teaching {}", bl.step_label.get())
                } else {
                    "Teach".to_string()
                }
            }))
        };

        let next_step = {
            let (teaching, on_next) = (self.teaching.clone(), self.on_next_step.clone());
            control("btn small", writing.clone(), move || on_next())
                .child(icon(Icon::ListPlus, 16))
                .text(" ")
                .child(E::new("span").class("live-btn-text").text("Next Step"))
                .bind_attr_with("style", move || (!teaching.get()).then(|| "display:none".to_string()))
        };

        let replay = {
            let (b, label, on_replay) = (self.clone(), self.step_label.clone(), self.on_replay.clone());
            control("btn small", writing, move || on_replay())
                .bind_attr_with("title", move || {
                    Some(b.title(format!("Replays the start path, the Setup and every Action before {}", b.step_label.get())))
                })
                .child(icon(Icon::Undo2, 16))
                .text(" ")
                .child(E::new("span").class("live-btn-text").text_with(move || format!("Replay to {}", label.get())))
        };

        let nav = self.on_navigate.clone();
        let items = vec![
            control("icon-btn", browsing.clone(), {
                let nav = nav.clone();
                move || nav("back")
            })
            .attr("aria-label", "Back")
            .child(icon(Icon::ArrowLeft, 16)),
            control("icon-btn", browsing.clone(), {
                let nav = nav.clone();
                move || nav("forward")
            })
            .attr("aria-label", "Forward")
            .child(icon(Icon::ArrowRight, 16)),
            control("icon-btn", browsing, move || nav("reload"))
                .attr("aria-label", "Reload")
                .child(icon(Icon::RotateCw, 16)),
            form,
            E::new("div").class("live-sep").attr("role", "separator"),
            pick,
            teach,
            next_step,
            replay,
        ];
        let root = E::new("div")
            .class("live-toolbar")
            .attr("role", "toolbar")
            .attr("aria-label", "Live Page")
            .children(items);
        let bar = root.el().clone();
        root.on("keydown", move |ev: Event| {
            let Some(k) = ev.dyn_ref::<KeyboardEvent>() else { return };
            let dir = match k.key().as_str() {
                "ArrowRight" => 1,
                "ArrowLeft" => -1,
                _ => return,
            };
            let Some(from) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else { return };
            if from.tag_name() == "INPUT" {
                return;
            }
            ev.prevent_default();
            step_focus(&bar, &from, dir);
        })
    }
}
