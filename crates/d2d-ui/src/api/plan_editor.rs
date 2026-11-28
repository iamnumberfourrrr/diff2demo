//! Port of `packages/studio/src/api/planEditor.ts`: a local Plan draft that autosaves to the server.
//!
//! [`use_plan_editor`] owns the draft: the `plan` signal is both what the screen shows and what is saved. An edit
//! schedules a save after a 500 ms pause. Saves run one at a time; edits made while one is in flight are sent by the
//! same loop. Server state replaces the draft only while nothing local is pending (`status` is `Clean`). Leaving the
//! screen saves what is pending instead of dropping it.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use d2d_api::{DemoDetail, Plan};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use crate::api::client::{self, Failure};
use crate::api::store;
use crate::rt::{effect, on_cleanup, Signal};

/// Pause after the last edit before the draft is saved.
const DEBOUNCE_MS: i32 = 500;

/// What the save indicator shows. `Invalid` is a 400 from the server (the draft fails validation); `Error` is anything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveStatus {
    Clean,
    Dirty,
    Saving,
    Invalid,
    Error,
}

/// The screen's handle: read `plan`, `status` and `failure`; change the draft through [`PlanEditor::edit`].
#[derive(Clone)]
pub struct PlanEditor {
    pub plan: Signal<Plan>,
    pub status: Signal<SaveStatus>,
    pub failure: Signal<Option<Failure>>,
    inner: Rc<Inner>,
}

/// Shared save state. `edits` counts local changes and `saved` the last one the server accepted.
struct Inner {
    did: String,
    plan: Signal<Plan>,
    status: Signal<SaveStatus>,
    failure: Signal<Option<Failure>>,
    edits: Cell<u64>,
    saved: Cell<u64>,
    running: Cell<bool>,
    /// The pending debounce timer, if any.
    timer: Cell<Option<i32>>,
    /// The debounce callback. Owned here so it lives as long as the timer can fire.
    fire: Closure<dyn FnMut()>,
}

/// Autosaving Plan editor for one Demo. `demo` is read reactively, so a store refresh of the Demo reaches the draft
/// once nothing local is pending. The Demo id is taken once, when the editor is created (the screen is keyed by Demo).
pub fn use_plan_editor(demo: impl Fn() -> DemoDetail + 'static) -> PlanEditor {
    let first = demo();
    let inner = new_inner(first.summary.id.clone(), first.plan);
    let editor = PlanEditor {
        plan: inner.plan.clone(),
        status: inner.status.clone(),
        failure: inner.failure.clone(),
        inner: inner.clone(),
    };

    let (status, plan) = (inner.status.clone(), inner.plan.clone());
    effect(move || {
        let server = demo().plan;
        if adopts_server(status.get()) {
            plan.set(server);
        }
    });

    let leaving = inner.clone();
    on_cleanup(move || {
        if let Some(handle) = leaving.timer.take() {
            clear_timer(handle);
            spawn_local(save(leaving.clone()));
        }
    });

    editor
}

impl PlanEditor {
    /// Apply `change` to the draft and schedule a save. The TS `edit` callback.
    pub fn edit(&self, change: impl FnOnce(&Plan) -> Plan) {
        let next = self.plan.with_untracked(change);
        self.plan.set(next);
        self.inner.edits.set(self.inner.edits.get() + 1);
        self.status.set_if_changed(status_after_edit(self.status.get_untracked()));
        schedule(&self.inner);
    }
}

fn new_inner(did: String, plan: Plan) -> Rc<Inner> {
    Rc::new_cyclic(|weak: &Weak<Inner>| {
        let weak = weak.clone();
        let fire = Closure::wrap(Box::new(move || {
            if let Some(inner) = weak.upgrade() {
                inner.timer.set(None);
                spawn_local(save(inner));
            }
        }) as Box<dyn FnMut()>);
        Inner {
            did,
            plan: Signal::new(plan),
            status: Signal::new(SaveStatus::Clean),
            failure: Signal::new(None),
            edits: Cell::new(0),
            saved: Cell::new(0),
            running: Cell::new(false),
            timer: Cell::new(None),
            fire,
        }
    })
}

/// Restart the debounce: a new edit always pushes the save out by the full pause.
fn schedule(inner: &Inner) {
    let Some(window) = web_sys::window() else { return };
    if let Some(handle) = inner.timer.take() {
        window.clear_timeout_with_handle(handle);
    }
    inner
        .timer
        .set(window.set_timeout_with_callback_and_timeout_and_arguments_0(inner.fire.as_ref().unchecked_ref(), DEBOUNCE_MS).ok());
}

fn clear_timer(handle: i32) {
    if let Some(window) = web_sys::window() {
        window.clear_timeout_with_handle(handle);
    }
}

/// Run the save loop unless one is already running (the running loop picks up later edits).
async fn save(inner: Rc<Inner>) {
    if inner.running.replace(true) {
        return;
    }
    save_pending(&inner).await;
    inner.running.set(false);
}

async fn save_pending(inner: &Inner) {
    while needs_save(inner.edits.get(), inner.saved.get()) {
        let target = inner.edits.get();
        let body = inner.plan.get_untracked();
        inner.status.set_if_changed(SaveStatus::Saving);
        match client::save_plan(&inner.did, &body).await {
            Ok(detail) => {
                inner.saved.set(target);
                inner.failure.set(None);
                store::put_demo(detail);
            }
            Err(failure) => {
                inner.status.set(status_on_failure(&failure));
                inner.failure.set(Some(failure));
                return;
            }
        }
    }
    inner.status.set_if_changed(SaveStatus::Clean);
}

/// Whether a save is owed: some local edit is not on the server yet.
fn needs_save(edits: u64, saved: u64) -> bool {
    edits != saved
}

/// Server state may replace the draft only when nothing local is pending.
fn adopts_server(status: SaveStatus) -> bool {
    status == SaveStatus::Clean
}

/// An edit during a save keeps `Saving` (the loop sends it); any other state becomes `Dirty`.
fn status_after_edit(current: SaveStatus) -> SaveStatus {
    if current == SaveStatus::Saving {
        SaveStatus::Saving
    } else {
        SaveStatus::Dirty
    }
}

/// HTTP 400 means the server rejected the draft (`Invalid`); anything else is an `Error`.
fn status_on_failure(failure: &Failure) -> SaveStatus {
    if failure.status == Some(400) {
        SaveStatus::Invalid
    } else {
        SaveStatus::Error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(status: Option<u16>) -> Failure {
        Failure { message: "nope".into(), details: Vec::new(), status }
    }

    #[test]
    fn a_save_is_owed_until_the_server_has_the_last_edit() {
        assert!(!needs_save(0, 0));
        assert!(!needs_save(3, 3));
        assert!(needs_save(4, 3));
    }

    #[test]
    fn only_a_clean_draft_adopts_the_server_plan() {
        assert!(adopts_server(SaveStatus::Clean));
        for status in [SaveStatus::Dirty, SaveStatus::Saving, SaveStatus::Invalid, SaveStatus::Error] {
            assert!(!adopts_server(status), "{status:?} must keep the local draft");
        }
    }

    #[test]
    fn an_edit_marks_dirty_but_never_interrupts_a_save() {
        assert_eq!(status_after_edit(SaveStatus::Saving), SaveStatus::Saving);
        for status in [SaveStatus::Clean, SaveStatus::Dirty, SaveStatus::Invalid, SaveStatus::Error] {
            assert_eq!(status_after_edit(status), SaveStatus::Dirty);
        }
    }

    #[test]
    fn a_400_is_invalid_and_anything_else_is_an_error() {
        assert_eq!(status_on_failure(&failure(Some(400))), SaveStatus::Invalid);
        assert_eq!(status_on_failure(&failure(Some(500))), SaveStatus::Error);
        assert_eq!(status_on_failure(&failure(None)), SaveStatus::Error);
    }
}
