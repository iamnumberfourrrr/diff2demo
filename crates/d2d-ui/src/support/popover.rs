//! A top-bar popover: open state, closing on Escape or a press outside its root. Port of
//! lib/usePopover.ts. The document listeners exist only while the popover is open.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::Function;
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::{Event, KeyboardEvent, Node};

use crate::dom;
use crate::rt::{effect, on_cleanup, Signal};

type Slot = Rc<RefCell<Option<Listeners>>>;

struct Listeners {
    pointer: Closure<dyn FnMut(Event)>,
    key: Closure<dyn FnMut(Event)>,
}

#[derive(Clone)]
pub struct Popover {
    open: Signal<bool>,
    root: Rc<RefCell<Option<Node>>>,
    listeners: Slot,
}

impl Popover {
    /// Must be created inside the scope that owns the popover; the listeners are removed when
    /// that scope is disposed.
    pub fn new() -> Popover {
        let popover = Popover {
            open: Signal::new(false),
            root: Rc::default(),
            listeners: Rc::default(),
        };
        let (open, root, slot) = (popover.open.clone(), popover.root.clone(), popover.listeners.clone());
        effect(move || {
            if open.get() {
                attach(&open, &root, &slot);
            } else {
                detach(&slot);
            }
        });
        let slot = popover.listeners.clone();
        on_cleanup(move || detach(&slot));
        popover
    }

    /// Reading inside an effect subscribes to changes.
    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn set_open(&self, open: bool) {
        self.open.set(open);
    }

    /// The element that counts as "inside": presses within it do not close the popover.
    pub fn set_root(&self, node: &Node) {
        *self.root.borrow_mut() = Some(node.clone());
    }
}

fn attach(open: &Signal<bool>, root: &Rc<RefCell<Option<Node>>>, slot: &Slot) {
    detach(slot);
    let Some(doc) = dom::document() else { return };

    let (pointer_open, pointer_root) = (open.clone(), root.clone());
    let pointer = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
        let inside = match (
            event.target().and_then(|t| t.dyn_into::<Node>().ok()),
            pointer_root.borrow().as_ref(),
        ) {
            (Some(target), Some(root)) => root.contains(Some(&target)),
            _ => false,
        };
        if !inside {
            pointer_open.set(false);
        }
    });

    let key_open = open.clone();
    let key = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
        if event.dyn_ref::<KeyboardEvent>().is_some_and(|k| k.key() == "Escape") {
            key_open.set(false);
        }
    });

    let _ = doc.add_event_listener_with_callback("pointerdown", pointer.as_ref().unchecked_ref::<Function>());
    let _ = doc.add_event_listener_with_callback("keydown", key.as_ref().unchecked_ref::<Function>());
    *slot.borrow_mut() = Some(Listeners { pointer, key });
}

/// Removes the document listeners. The closures are dropped later: this can run from a
/// listener's own call (Escape closes the popover), and a closure must not drop mid-call.
fn detach(slot: &Slot) {
    let Some(old) = slot.borrow_mut().take() else { return };
    if let Some(doc) = dom::document() {
        let _ = doc.remove_event_listener_with_callback("pointerdown", old.pointer.as_ref().unchecked_ref::<Function>());
        let _ = doc.remove_event_listener_with_callback("keydown", old.key.as_ref().unchecked_ref::<Function>());
    }
    dom::drop_later(old);
}
