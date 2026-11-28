//! Thin helpers over web-sys: element creation, listeners, reactive bindings and keyed regions.
//! Browser-only: nothing here runs on the host, so host tests cover the pure modules instead.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::{closure::Closure, throw_str, JsCast};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Document, Element, Event, EventTarget, Node, Window};

use crate::rt::{effect, on_cleanup, Scope, Signal};

pub fn window() -> Option<Window> {
    web_sys::window()
}

pub fn document() -> Option<Document> {
    window()?.document()
}

/// Creates an element. Tags are literals, so failure means the DOM itself is broken: throw
/// rather than hand back a half-built node.
pub fn create(tag: &str) -> Element {
    document()
        .and_then(|d| d.create_element(tag).ok())
        .unwrap_or_else(|| throw_str("cannot create element"))
}

pub fn text(value: &str) -> Node {
    document()
        .map(|d| d.create_text_node(value).unchecked_into::<Node>())
        .unwrap_or_else(|| throw_str("no document"))
}

/// Appends `child` to `parent`. Builders only ever insert into element parents, so the
/// hierarchy error that `append_child` reports cannot happen; the result is ignored.
pub fn append(parent: &Node, child: &Node) {
    let _ = parent.append_child(child);
}

pub fn set_attr(el: &Element, name: &str, value: &str) {
    let _ = el.set_attribute(name, value);
}

/// Adds an event listener that lives as long as the enclosing scope.
pub fn listen(target: &EventTarget, event: &'static str, f: impl FnMut(Event) + 'static) {
    let closure = Closure::<dyn FnMut(Event)>::new(f);
    let _ = target.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref());
    let target = target.clone();
    on_cleanup(move || {
        let _ = target.remove_event_listener_with_callback(event, closure.as_ref().unchecked_ref());
        drop_later(closure);
    });
}

/// Drops a closure after the current task. A handler can be the thing that tears its own
/// listener down (a click that disposes the region holding it), and wasm-bindgen aborts when a
/// closure is dropped while it is running.
pub fn drop_later<T: 'static>(value: T) {
    spawn_local(async move { drop(value) });
}

/// Keeps `el`'s attribute `name` equal to `f()`; `None` removes it.
pub fn bind_attr(el: &Element, name: &'static str, f: impl Fn() -> Option<String> + 'static) {
    let el = el.clone();
    effect(move || match f() {
        Some(value) => set_attr(&el, name, &value),
        None => {
            let _ = el.remove_attribute(name);
        }
    });
}

/// Keeps `node`'s text equal to `f()`.
pub fn bind_text(node: &Node, f: impl Fn() -> String + 'static) {
    let node = node.clone();
    effect(move || node.set_text_content(Some(&f())));
}

/// Renders `build(key)` between two comment markers, rebuilding only when `key()` changes.
/// The rows are owned by a scope created here, under the caller, rather than by the effect: an effect's re-run
/// disposes what it owns, which would kill the listeners of rows that an equal key keeps on screen. The build
/// runs untracked, so only `key` drives rebuilds.
pub fn region<K: PartialEq + 'static>(
    parent: &Node,
    key: impl Fn() -> K + 'static,
    build: impl Fn(&K) -> Vec<Node> + 'static,
) {
    let Some(doc) = document() else { return };
    let start = doc.create_comment("").unchecked_into::<Node>();
    let end = doc.create_comment("").unchecked_into::<Node>();
    append(parent, &start);
    append(parent, &end);
    let rows = Scope::new(|| ()).0;
    let state: Rc<RefCell<Option<K>>> = Rc::new(RefCell::new(None));
    effect(move || {
        let next = key();
        if state.borrow().as_ref().is_some_and(|k| *k == next) {
            return;
        }
        let nodes = rows.rebuild(|| build(&next));
        clear_between(&start, &end);
        if let Some(parent) = end.parent_node() {
            for node in &nodes {
                let _ = parent.insert_before(node, Some(&end));
            }
        }
        *state.borrow_mut() = Some(next);
    });
}

fn clear_between(start: &Node, end: &Node) {
    let Some(parent) = start.parent_node() else { return };
    while let Some(node) = start.next_sibling() {
        if node.is_same_node(Some(end)) {
            break;
        }
        let _ = parent.remove_child(&node);
    }
}

/// Reads a value from localStorage. Storage can be blocked (privacy modes), so failures read as absent.
pub fn storage_get(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

/// Writes localStorage; a quota or blocked-storage error only loses persistence, so it is ignored.
pub fn storage_set(key: &str, value: &str) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(key, value);
    }
}

pub fn storage_remove(key: &str) {
    if let Some(storage) = storage() {
        let _ = storage.remove_item(key);
    }
}

fn storage() -> Option<web_sys::Storage> {
    window()?.local_storage().ok().flatten()
}

/// Sets or clears `<html data-theme>`, which base.css reads to switch `color-scheme`.
pub fn set_root_theme(theme: Option<&str>) {
    let Some(root) = document().and_then(|d| d.document_element()) else { return };
    match theme {
        Some(value) => set_attr(&root, "data-theme", value),
        None => {
            let _ = root.remove_attribute("data-theme");
        }
    }
}

/// True when the media query matches (used for the sidebar's default open state).
pub fn media_matches(query: &str) -> bool {
    window()
        .and_then(|w| w.match_media(query).ok().flatten())
        .is_some_and(|m| m.matches())
}

/// Namespace for SVG elements: `createElement` would make them unknown HTML elements that render nothing.
const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// Chainable builder over one element, so a component reads as its markup and nests in one expression.
/// It holds only the element; listeners and bindings it attaches live as long as the element's scope.
pub struct E(Element);

impl E {
    pub fn new(tag: &str) -> E {
        E(create(tag))
    }

    /// An SVG element (icons, the logo), created in the SVG namespace.
    pub fn svg(tag: &str) -> E {
        let Some(doc) = document() else { throw_str("no document") };
        match doc.create_element_ns(Some(SVG_NS), tag) {
            Ok(el) => E(el),
            Err(_) => throw_str(&format!("cannot create <{tag}>")),
        }
    }

    pub fn class(self, value: &str) -> E {
        set_attr(&self.0, "class", value);
        self
    }

    pub fn attr(self, name: &str, value: &str) -> E {
        set_attr(&self.0, name, value);
        self
    }

    /// Boolean attribute (`hidden`, `disabled`): present when `on`, absent otherwise.
    pub fn flag(self, name: &str, on: bool) -> E {
        if on {
            set_attr(&self.0, name, "");
        } else {
            let _ = self.0.remove_attribute(name);
        }
        self
    }

    /// `aria-current="page"` on the link that is the current page; absent otherwise, as in the TS markup.
    pub fn current(self, on: bool) -> E {
        if on {
            set_attr(&self.0, "aria-current", "page");
        }
        self
    }

    pub fn text(self, value: &str) -> E {
        append(self.as_node(), &text(value));
        self
    }

    /// Text kept equal to `f()`: the text node is updated in place when a signal read by `f` changes.
    pub fn text_with(self, f: impl Fn() -> String + 'static) -> E {
        let node = text("");
        bind_text(&node, f);
        append(self.as_node(), &node);
        self
    }

    pub fn child(self, c: E) -> E {
        append(self.as_node(), c.as_node());
        self
    }

    pub fn children(self, cs: impl IntoIterator<Item = E>) -> E {
        for c in cs {
            append(self.as_node(), c.as_node());
        }
        self
    }

    pub fn bind_attr_with(self, name: &'static str, f: impl Fn() -> Option<String> + 'static) -> E {
        bind_attr(&self.0, name, f);
        self
    }

    pub fn on(self, event: &'static str, f: impl FnMut(Event) + 'static) -> E {
        listen(self.0.unchecked_ref::<EventTarget>(), event, f);
        self
    }

    pub fn on_click(self, mut f: impl FnMut() + 'static) -> E {
        self.on("click", move |_| f())
    }

    /// Class list kept equal to `f()` (a whole `class` string, so it replaces any static `.class`).
    pub fn bind_class(self, f: impl Fn() -> String + 'static) -> E {
        bind_attr(&self.0, "class", move || Some(f()));
        self
    }

    /// Boolean attribute (`disabled`, `hidden`, `open`) kept equal to `f()`.
    pub fn bind_flag(self, name: &'static str, f: impl Fn() -> bool + 'static) -> E {
        bind_attr(&self.0, name, move || f().then(String::new));
        self
    }

    /// Two-way binding of an `<input>`/`<textarea>`/`<select>` value to `signal`: typing writes the signal,
    /// writing the signal updates the field (skipped when equal, so the caret does not jump while typing).
    pub fn bind_value(self, signal: Signal<String>) -> E {
        let el = self.0.clone();
        let read = signal.clone();
        effect(move || {
            let next = read.get();
            if control_value(&el).as_deref() != Some(next.as_str()) {
                set_control_value(&el, &next);
            }
        });
        let el = self.0.clone();
        self.on("input", move |_| {
            if let Some(v) = control_value(&el) {
                signal.set_if_changed(v);
            }
        })
    }

    /// Two-way binding of a checkbox's `checked` to `signal`.
    pub fn bind_checked(self, signal: Signal<bool>) -> E {
        let el = self.0.clone();
        let read = signal.clone();
        effect(move || {
            if let Some(input) = el.dyn_ref::<web_sys::HtmlInputElement>() {
                input.set_checked(read.get());
            }
        });
        let el = self.0.clone();
        self.on("change", move |_| {
            if let Some(input) = el.dyn_ref::<web_sys::HtmlInputElement>() {
                signal.set_if_changed(input.checked());
            }
        })
    }

    /// A `submit` listener that cancels the browser's own form navigation first.
    pub fn on_submit(self, mut f: impl FnMut() + 'static) -> E {
        self.on("submit", move |ev| {
            ev.prevent_default();
            f();
        })
    }

    /// Keyed child region (see `region`): the children are rebuilt when `key` changes.
    pub fn region<K: PartialEq + 'static>(
        self,
        key: impl Fn() -> K + 'static,
        build: impl Fn(&K) -> Vec<E> + 'static,
    ) -> E {
        region(self.as_node(), key, move |k| build(k).into_iter().map(E::into_node).collect());
        self
    }

    fn as_node(&self) -> &Node {
        self.0.unchecked_ref::<Node>()
    }

    pub fn into_node(self) -> Node {
        self.0.unchecked_into::<Node>()
    }

    pub fn el(&self) -> &Element {
        &self.0
    }
}

/// Current value of a form control (`input`, `textarea`, `select`); `None` for any other element.
fn control_value(el: &Element) -> Option<String> {
    if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        Some(i.value())
    } else if let Some(t) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        Some(t.value())
    } else {
        el.dyn_ref::<web_sys::HtmlSelectElement>().map(|s| s.value())
    }
}

fn set_control_value(el: &Element, value: &str) {
    if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        i.set_value(value);
    } else if let Some(t) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        t.set_value(value);
    } else if let Some(s) = el.dyn_ref::<web_sys::HtmlSelectElement>() {
        s.set_value(value);
    }
}

/// The element with `id`, if the page has one.
pub fn by_id(id: &str) -> Option<Element> {
    document()?.get_element_by_id(id)
}

/// Calls `f` every `ms` milliseconds until the returned guard runs. The guard is meant for `on_cleanup`.
pub fn interval(ms: i32, f: impl FnMut() + 'static) -> Box<dyn FnOnce()> {
    let Some(win) = window() else { return Box::new(|| ()) };
    let cb = Closure::<dyn FnMut()>::new(f);
    let id = win
        .set_interval_with_callback_and_timeout_and_arguments_0(cb.as_ref().unchecked_ref(), ms)
        .unwrap_or(0);
    Box::new(move || {
        win.clear_interval_with_handle(id);
        drop_later(cb);
    })
}

/// Current time in epoch milliseconds, as `Date.now()` gives it (the relative-time and countdown readers need it).
pub fn now_ms() -> f64 {
    js_sys::Date::now()
}
