//! Port of `packages/studio/src/components/live/useLiveInput.ts`: the author's input to the Live Page, sent in order.
//! Events gathered during one animation frame go in one request, and the next request waits for the previous answer.
//! Moves in a batch collapse to the latest one, and consecutive wheel turns add up, so a fast scroll is one step.

use std::cell::RefCell;
use std::rc::Rc;

use d2d_api::live::{LiveInput, LiveResult};
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_futures::spawn_local;

use crate::api::client::{self, Failure};
use crate::dom;
use crate::rt::on_cleanup;

/// Merges consecutive moves (keeping the last) and consecutive wheel turns (summing the deltas, keeping the last position).
pub fn coalesce(events: Vec<LiveInput>) -> Vec<LiveInput> {
    let mut out: Vec<LiveInput> = Vec::with_capacity(events.len());
    for e in events {
        if let Some(prev) = out.last_mut() {
            match (prev, &e) {
                (LiveInput::Move { x, y }, LiveInput::Move { x: nx, y: ny }) => {
                    *x = *nx;
                    *y = *ny;
                    continue;
                }
                (LiveInput::Wheel { x, y, dx, dy }, LiveInput::Wheel { x: nx, y: ny, dx: ndx, dy: ndy }) => {
                    *x = *nx;
                    *y = *ny;
                    *dx += *ndx;
                    *dy += *ndy;
                    continue;
                }
                _ => {}
            }
        }
        out.push(e);
    }
    out
}

struct Queue {
    did: String,
    events: Vec<LiveInput>,
    /// The animation frame that will flush the queue, when one is scheduled.
    frame: Option<i32>,
    busy: bool,
    gone: bool,
    on_result: Rc<dyn Fn(LiveResult)>,
    on_error: Rc<dyn Fn(Failure)>,
}

/// The input channel of one Live Page. Cloning shares the queue.
#[derive(Clone)]
pub struct LiveInputs(Rc<RefCell<Queue>>);

/// A channel to the Live Page of `did`. `on_result` gets each answer and `on_error` each failure. Both stop, and
/// queued input is dropped, when the enclosing scope is disposed.
pub fn live_inputs(
    did: &str,
    on_result: impl Fn(LiveResult) + 'static,
    on_error: impl Fn(Failure) + 'static,
) -> LiveInputs {
    let inputs = LiveInputs(Rc::new(RefCell::new(Queue {
        did: did.to_owned(),
        events: Vec::new(),
        frame: None,
        busy: false,
        gone: false,
        on_result: Rc::new(on_result),
        on_error: Rc::new(on_error),
    })));
    let owned = inputs.clone();
    on_cleanup(move || owned.dispose());
    inputs
}

impl LiveInputs {
    /// Queues one event; the queue is sent on the next animation frame.
    pub fn push(&self, event: LiveInput) {
        let schedule = {
            let mut q = self.0.borrow_mut();
            if q.gone {
                return;
            }
            q.events.push(event);
            q.frame.is_none()
        };
        if !schedule {
            return;
        }
        let me = self.clone();
        let callback = Closure::once_into_js(move |_: f64| me.flush());
        let id = dom::window().and_then(|w| w.request_animation_frame(callback.unchecked_ref()).ok());
        self.0.borrow_mut().frame = id;
    }

    /// Sends the queue as one request, unless one is already in flight (its end sends what came meanwhile).
    fn flush(&self) {
        let (did, batch) = {
            let mut q = self.0.borrow_mut();
            q.frame = None;
            if q.busy || q.gone || q.events.is_empty() {
                return;
            }
            q.busy = true;
            (q.did.clone(), coalesce(std::mem::take(&mut q.events)))
        };
        let me = self.clone();
        spawn_local(async move {
            let answer = client::live_input(&did, batch).await;
            let (on_result, on_error, gone) = {
                let q = me.0.borrow();
                (q.on_result.clone(), q.on_error.clone(), q.gone)
            };
            if gone {
                return;
            }
            match answer {
                Ok(result) => on_result(result),
                Err(e) => on_error(e),
            }
            let more = {
                let mut q = me.0.borrow_mut();
                q.busy = false;
                !q.gone && !q.events.is_empty()
            };
            if more {
                me.flush();
            }
        });
    }

    fn dispose(&self) {
        let frame = {
            let mut q = self.0.borrow_mut();
            q.gone = true;
            q.events.clear();
            q.frame.take()
        };
        if let (Some(id), Some(window)) = (frame, dom::window()) {
            let _ = window.cancel_animation_frame(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2d_api::live::MouseButton;

    fn mv(x: f64, y: f64) -> LiveInput {
        LiveInput::Move { x, y }
    }

    fn wheel(x: f64, y: f64, dx: f64, dy: f64) -> LiveInput {
        LiveInput::Wheel { x, y, dx, dy }
    }

    #[test]
    fn consecutive_moves_collapse_to_the_last() {
        assert_eq!(coalesce(vec![mv(1.0, 1.0), mv(2.0, 3.0), mv(4.0, 5.0)]), vec![mv(4.0, 5.0)]);
    }

    #[test]
    fn consecutive_wheel_turns_add_up_and_keep_the_last_position() {
        assert_eq!(coalesce(vec![wheel(0.0, 0.0, 1.0, 2.0), wheel(5.0, 6.0, 3.0, 4.0)]), vec![wheel(5.0, 6.0, 4.0, 6.0)]);
    }

    #[test]
    fn other_events_separate_the_runs() {
        let down = LiveInput::Down { x: 1.0, y: 1.0, button: MouseButton::Left, click_count: 1 };
        let out = coalesce(vec![mv(1.0, 1.0), down.clone(), mv(2.0, 2.0), wheel(0.0, 0.0, 1.0, 1.0), wheel(0.0, 0.0, 1.0, 1.0)]);
        assert_eq!(out, vec![mv(1.0, 1.0), down, mv(2.0, 2.0), wheel(0.0, 0.0, 2.0, 2.0)]);
    }
}
