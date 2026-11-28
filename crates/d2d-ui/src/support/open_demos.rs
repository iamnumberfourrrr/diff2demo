//! Demo tabs open in this browser, in tab order. Kept in localStorage so they survive a reload.
//! Port of lib/openDemos.ts.

use wasm_bindgen_futures::spawn_local;

use crate::api::client;
use crate::dom;
use crate::rt::Signal;

const KEY: &str = "diff2demo.openDemos";

thread_local! {
    static TABS: Signal<Vec<String>> = Signal::new(read());
}

/// Anything that is not a JSON array of strings reads as no tabs (TS: the same fallback).
fn read() -> Vec<String> {
    let Some(raw) = dom::storage_get(KEY) else { return Vec::new() };
    match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(serde_json::Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| match item {
                serde_json::Value::String(id) => Some(id),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn current() -> Vec<String> {
    TABS.with(|tabs| tabs.get_untracked())
}

fn write(next: Vec<String>) {
    if let Ok(raw) = serde_json::to_string(&next) {
        dom::storage_set(KEY, &raw);
    }
    TABS.with(|tabs| tabs.set(next));
}

/// The open Demo tabs, in tab order. Reading inside an effect subscribes to changes.
pub fn tabs() -> Vec<String> {
    TABS.with(|tabs| tabs.get())
}

/// Opens a Demo as a tab. A no-op when its tab is already open.
pub fn open(did: &str) {
    let mut next = current();
    if next.iter().any(|id| id == did) {
        return;
    }
    next.push(did.to_owned());
    write(next);
}

/// Closes a Demo's tab and, with it, the Demo's Live Page. The server call runs even when no
/// tab was open, as in TS; its failure is ignored because the tab is already gone.
pub fn close(did: &str) {
    let current = current();
    if current.iter().any(|id| id == did) {
        write(current.into_iter().filter(|id| id != did).collect());
    }
    let did = did.to_owned();
    spawn_local(async move {
        let _ = client::close_live(&did).await;
    });
}
