//! Port of `packages/studio/src/components/live/LiveSurface.tsx`: the streamed page. In browse mode the author's
//! pointer, wheel and keys go to the page; in Pick mode the pointer asks what is under it and a click picks it. The
//! stage draws the overlays (boxes, menus) as children of the frame.

use std::cell::Cell;
use std::rc::Rc;

use d2d_api::live::{KeyPhase, LiveInput, LiveState, MouseButton};
use d2d_api::{LivePageView, Rect};
use wasm_bindgen::JsCast;
use web_sys::{ClipboardEvent, CompositionEvent, Element, Event, HtmlElement, KeyboardEvent, Node, PointerEvent, WheelEvent};

use super::frames::follow_frames;
use crate::dom::{self, now_ms, E};
use crate::rt::{memo, Signal};

/// Hover feedback in Pick mode asks the server at most this often (ms).
const HOVER_MS: f64 = 100.0;

/// The reports the surface makes. Each is the TS prop of the same name.
#[derive(Clone)]
pub struct Handlers {
    pub input: Rc<dyn Fn(LiveInput)>,
    pub hover_at: Rc<dyn Fn(f64, f64)>,
    pub pick_at: Rc<dyn Fn(f64, f64)>,
    pub escape: Rc<dyn Fn()>,
    pub copy: Rc<dyn Fn()>,
}

/// A box on the Live Page as CSS percentages of the stage, so overlays scale with the stream (TS `boxPercent`).
pub fn box_style(rect: Rect, (w, h): (f64, f64)) -> String {
    format!(
        "left:{}%;top:{}%;width:{}%;height:{}%",
        rect.x / w * 100.0,
        rect.y / h * 100.0,
        rect.width / w * 100.0,
        rect.height / h * 100.0
    )
}

/// Where a panel under a box goes: its left edge at the box and its top at the box's bottom edge.
pub fn below_style(rect: Rect, (w, h): (f64, f64)) -> String {
    format!("left:{}%;top:{}%", rect.x / w * 100.0, (rect.y + rect.height) / h * 100.0)
}

/// What the surface needs from the Live Page at the moment an event or class is read.
#[derive(Clone, Copy)]
struct Now {
    interactive: bool,
    vp: (f64, f64),
    teach: bool,
}

fn read(live: &Signal<Option<LivePageView>>) -> Now {
    live.with(|l| match l {
        Some(v) => Now {
            interactive: matches!(v.state, LiveState::Live),
            vp: (f64::from(v.viewport.width), f64::from(v.viewport.height)),
            teach: v.teach,
        },
        None => Now { interactive: false, vp: (1.0, 1.0), teach: false },
    })
}

/// The mouse button of a DOM `button` number; anything but right or middle is the left button (TS `BUTTONS`).
fn button_of(button: i16) -> MouseButton {
    match button {
        1 => MouseButton::Middle,
        2 => MouseButton::Right,
        _ => MouseButton::Left,
    }
}

/// The event's target as an element, when it is one.
fn current(ev: &Event) -> Option<Element> {
    ev.current_target().and_then(|t| t.dyn_into::<Element>().ok())
}

/// Pencil ring where the author pressed: red while Teach records it, blue otherwise. Removes itself when drawn.
fn mark(frame: &Element, (x, y): (f64, f64), vp: (f64, f64), teach: bool) {
    let span = E::new("span")
        .class(if teach { "live-mark teach" } else { "live-mark" })
        .attr("style", &format!("left:{}%;top:{}%", x / vp.0 * 100.0, y / vp.1 * 100.0))
        .attr("aria-hidden", "true");
    let node = span.el().clone();
    let span = span.on("animationend", move |_| node.remove());
    dom::append(frame.unchecked_ref::<Node>(), &span.into_node());
}

/// Everything the surface's event handlers share.
#[derive(Clone)]
struct Ctx {
    live: Signal<Option<LivePageView>>,
    picking: Signal<bool>,
    handlers: Handlers,
    composing: Rc<Cell<bool>>,
    last_hover: Rc<Cell<f64>>,
    frame: Element,
}

impl Ctx {
    /// Client coordinates → Live Page CSS px (TS `at`).
    fn at(&self, client_x: f64, client_y: f64, vp: (f64, f64)) -> (f64, f64) {
        let r = self.frame.get_bounding_client_rect();
        (
            ((client_x - r.left()) / r.width() * vp.0).round(),
            ((client_y - r.top()) / r.height() * vp.1).round(),
        )
    }

    fn surface_class(&self) -> String {
        let now = read(&self.live);
        let mut class = String::from("live-surface");
        if self.picking.get() {
            class.push_str(" picking");
        }
        if !now.interactive {
            class.push_str(" inert");
        }
        class
    }

    fn pointer_down(&self, ev: &Event) {
        if let Some(el) = current(ev).and_then(|el| el.dyn_into::<HtmlElement>().ok()) {
            let _ = el.focus();
        }
        let Some(p) = ev.dyn_ref::<PointerEvent>() else { return };
        let now = read(&self.live);
        if !now.interactive {
            return;
        }
        let (x, y) = self.at(f64::from(p.client_x()), f64::from(p.client_y()), now.vp);
        if self.picking.get_untracked() {
            if p.button() == 0 {
                (self.handlers.pick_at)(x, y);
            }
            return;
        }
        if let Some(el) = current(ev) {
            let _ = el.set_pointer_capture(p.pointer_id());
        }
        if p.button() == 0 {
            mark(&self.frame, (x, y), now.vp, now.teach);
        }
        (self.handlers.input)(LiveInput::Down {
            x,
            y,
            button: button_of(p.button()),
            click_count: p.detail().max(1) as u32,
        });
    }

    fn pointer_up(&self, ev: &Event) {
        let now = read(&self.live);
        if !now.interactive || self.picking.get_untracked() {
            return;
        }
        let Some(p) = ev.dyn_ref::<PointerEvent>() else { return };
        let (x, y) = self.at(f64::from(p.client_x()), f64::from(p.client_y()), now.vp);
        (self.handlers.input)(LiveInput::Up {
            x,
            y,
            button: button_of(p.button()),
            click_count: p.detail().max(1) as u32,
        });
    }

    fn pointer_move(&self, ev: &Event) {
        let now = read(&self.live);
        if !now.interactive {
            return;
        }
        let Some(p) = ev.dyn_ref::<PointerEvent>() else { return };
        let (x, y) = self.at(f64::from(p.client_x()), f64::from(p.client_y()), now.vp);
        if !self.picking.get_untracked() {
            (self.handlers.input)(LiveInput::Move { x, y });
            return;
        }
        let t = now_ms();
        if t - self.last_hover.get() < HOVER_MS {
            return;
        }
        self.last_hover.set(t);
        (self.handlers.hover_at)(x, y);
    }

    fn wheel(&self, ev: &Event) {
        let now = read(&self.live);
        if !now.interactive || self.picking.get_untracked() {
            return;
        }
        let Some(w) = ev.dyn_ref::<WheelEvent>() else { return };
        ev.prevent_default();
        let (x, y) = self.at(f64::from(w.client_x()), f64::from(w.client_y()), now.vp);
        // Firefox and some mice report lines or pages, not pixels.
        let unit = match w.delta_mode() {
            1 => 16.0,
            2 => now.vp.1,
            _ => 1.0,
        };
        (self.handlers.input)(LiveInput::Wheel { x, y, dx: w.delta_x() * unit, dy: w.delta_y() * unit });
    }

    fn key(&self, ev: &Event, phase: KeyPhase) {
        let Some(k) = ev.dyn_ref::<KeyboardEvent>() else { return };
        let key = k.key();
        let down = matches!(phase, KeyPhase::Down);
        let picking = self.picking.get_untracked();
        if key == "Escape" && picking {
            ev.prevent_default();
            if down {
                (self.handlers.escape)();
            }
            return;
        }
        let now = read(&self.live);
        if !now.interactive
            || picking
            || self.composing.get()
            || matches!(key.as_str(), "Process" | "Dead" | "Unidentified")
        {
            return;
        }
        let cmd = k.meta_key() || k.ctrl_key();
        let lower = key.to_lowercase();
        // Paste arrives as its own event with the clipboard text; let the browser fire it.
        if cmd && lower == "v" {
            return;
        }
        // Copy reads the Live Page's selection: the stream is a picture, so the browser has nothing to copy itself.
        if cmd && lower == "c" {
            ev.prevent_default();
            if down {
                (self.handlers.copy)();
            }
            return;
        }
        ev.prevent_default();
        ev.stop_propagation();
        (self.handlers.input)(LiveInput::Key { phase, key });
    }

    fn composition_end(&self, ev: &Event) {
        self.composing.set(false);
        let data = ev.dyn_ref::<CompositionEvent>().and_then(|c| c.data()).unwrap_or_default();
        let now = read(&self.live);
        if !data.is_empty() && now.interactive && !self.picking.get_untracked() {
            (self.handlers.input)(LiveInput::Text { text: data });
        }
    }

    fn paste(&self, ev: &Event) {
        let text = ev
            .dyn_ref::<ClipboardEvent>()
            .and_then(|c| c.clipboard_data())
            .and_then(|d| d.get_data("text/plain").ok())
            .unwrap_or_default();
        let now = read(&self.live);
        if text.is_empty() || !now.interactive || self.picking.get_untracked() {
            return;
        }
        ev.prevent_default();
        (self.handlers.input)(LiveInput::Text { text });
    }
}

/// The streamed page, with `overlays` (boxes, menus) drawn over it. The stream loads while `streaming` holds and the
/// Live Page is on screen; `epoch` reconnects it when the Live Page opens again.
pub fn live_surface(
    live: Signal<Option<LivePageView>>,
    streaming: Signal<bool>,
    epoch: Signal<u32>,
    picking: Signal<bool>,
    handlers: Handlers,
    overlays: Vec<E>,
) -> E {
    let live_url = live.clone();
    let url = memo(move || {
        live_url.with(|l| match l {
            Some(v) if streaming.get() && matches!(v.state, LiveState::Live | LiveState::Frozen | LiveState::Replaying) => {
                Some(format!("{}?e={}", v.stream_url, epoch.get()))
            }
            _ => None,
        })
    });
    let src = Signal::new(None);
    follow_frames(url, src.clone());

    let style_live = live.clone();
    let frame = E::new("div")
        .class("live-frame")
        .bind_attr_with("style", move || {
            style_live.with(|l| l.as_ref().map(|v| format!("--ar:{}", f64::from(v.viewport.width) / f64::from(v.viewport.height))))
        })
        .child(
            E::new("img")
                .class("live-img")
                .attr("alt", "")
                .attr("draggable", "false")
                .bind_attr_with("src", move || src.get()),
        )
        .children(overlays);
    let ctx = Ctx {
        live,
        picking,
        handlers,
        composing: Rc::new(Cell::new(false)),
        last_hover: Rc::new(Cell::new(0.0)),
        frame: frame.el().clone(),
    };

    E::new("div")
        .attr("tabindex", "0")
        .attr("role", "application")
        .attr("aria-label", "Live Page: the Target App. Click to use it; keys go to the page.")
        .bind_class({
            let c = ctx.clone();
            move || c.surface_class()
        })
        .on("pointerdown", {
            let c = ctx.clone();
            move |ev: Event| c.pointer_down(&ev)
        })
        .on("pointerup", {
            let c = ctx.clone();
            move |ev: Event| c.pointer_up(&ev)
        })
        .on("pointermove", {
            let c = ctx.clone();
            move |ev: Event| c.pointer_move(&ev)
        })
        .on("wheel", {
            let c = ctx.clone();
            move |ev: Event| c.wheel(&ev)
        })
        .on("keydown", {
            let c = ctx.clone();
            move |ev: Event| c.key(&ev, KeyPhase::Down)
        })
        .on("keyup", {
            let c = ctx.clone();
            move |ev: Event| c.key(&ev, KeyPhase::Up)
        })
        .on("compositionstart", {
            let c = ctx.clone();
            move |_: Event| c.composing.set(true)
        })
        .on("compositionend", {
            let c = ctx.clone();
            move |ev: Event| c.composition_end(&ev)
        })
        .on("paste", {
            let c = ctx.clone();
            move |ev: Event| c.paste(&ev)
        })
        .on("contextmenu", |ev: Event| ev.prevent_default())
        .child(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_style_is_percent_of_the_viewport() {
        let rect = Rect { x: 100.0, y: 50.0, width: 200.0, height: 25.0 };
        assert_eq!(box_style(rect, (1000.0, 500.0)), "left:10%;top:10%;width:20%;height:5%");
    }

    #[test]
    fn below_style_puts_the_panel_under_the_box() {
        let rect = Rect { x: 100.0, y: 50.0, width: 200.0, height: 25.0 };
        assert_eq!(below_style(rect, (1000.0, 500.0)), "left:10%;top:15%");
    }
}
