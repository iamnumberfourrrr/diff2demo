//! The frames a page holds, as the engine needs them: which realm (session plus execution context) each `>>>`
//! frame runs in, and whether requests are still in flight for `waitUntil`.
//!
//! Same-process iframes share the page's CDP session and report their execution contexts on it. Out-of-process
//! iframes (cross-site, under site isolation) are separate targets that the page auto-attaches; each has its own
//! session and contexts. Both are found by the frame id that `DOM.describeNode` gives the iframe element.
//! Events are drained at `sync`, not pushed into shared state, so nothing here needs a lock.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use d2d_types::Result;
use serde_json::{Value, json};

use crate::cdp::{Event, Session as CdpSession};
use crate::js::Geometry;

/// Where an expression runs: a session, optionally one execution context of it (a frame's default world).
/// `offset` is where that frame's origin sits in the top page's viewport, so hit geometry becomes mouse coordinates.
#[derive(Clone)]
pub struct Realm {
    pub session: CdpSession,
    pub context: Option<i64>,
    pub offset: (f64, f64),
}

impl Realm {
    /// The top document of a page.
    pub fn top(session: CdpSession) -> Realm {
        Realm { session, context: None, offset: (0.0, 0.0) }
    }

    /// Evaluates `expr` here and returns its value by value (a promise is awaited).
    pub fn eval(&self, expr: &str) -> Result<Value> {
        crate::page::eval_in(&self.session, self.context, expr, true)
    }
}

/// The events a tracker needs: context lifecycle and iframe attach/detach. Everything else is dropped at the source.
fn wanted(method: &str) -> bool {
    matches!(
        method,
        "Runtime.executionContextCreated"
            | "Runtime.executionContextDestroyed"
            | "Runtime.executionContextsCleared"
            | "Target.attachedToTarget"
            | "Target.detachedFromTarget"
    )
}

/// One session's execution contexts and child frames.
struct Tracker {
    session: CdpSession,
    /// The frame id of an out-of-process iframe. None for the page's own session.
    frame_id: Option<String>,
    /// Frame id → default execution context, for frames that share this session.
    contexts: HashMap<String, i64>,
    /// This session's events in the order Chrome sent them. A context cleared after it was created must drop it, and
    /// a create after a clear must keep it, so these cannot come from separate channels drained in a fixed order.
    events: Receiver<Event>,
}

impl Tracker {
    /// Subscribes before enabling, so nothing created during setup is missed.
    fn new(session: CdpSession, frame_id: Option<String>) -> Result<Tracker> {
        let (tx, events) = mpsc::channel();
        // The handler unsubscribes itself once the tracker (and so the receiver) is gone.
        session.conn.on_until(session.scope(), None, move |_, e| !wanted(&e.method) || tx.send(e.clone()).is_ok());
        let t = Tracker { session, frame_id, contexts: HashMap::new(), events };
        t.session.call("Runtime.enable", json!({}))?;
        t.session.call("DOM.enable", json!({}))?;
        // Out-of-process iframes are attached here. `flatten` delivers their messages on this same connection.
        t.session.call(
            "Target.setAutoAttach",
            json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}),
        )?;
        Ok(t)
    }

    /// Applies the context events received since the last call, in order, and returns the attach/detach events
    /// for the caller to act on.
    fn drain(&mut self) -> Vec<Event> {
        let mut topology = Vec::new();
        for ev in self.events.try_iter() {
            match ev.method.as_str() {
                "Runtime.executionContextCreated" => {
                    // Only default worlds: the isolated worlds extensions and the devtools create are not the page's own JS.
                    let aux = ev.params.pointer("/context/auxData");
                    if aux.and_then(|a| a.get("isDefault")).and_then(Value::as_bool) == Some(true) {
                        let frame = aux.and_then(|a| a.get("frameId")).and_then(Value::as_str);
                        let id = ev.params.pointer("/context/id").and_then(Value::as_i64);
                        if let (Some(f), Some(id)) = (frame, id) {
                            self.contexts.insert(f.to_owned(), id);
                        }
                    }
                }
                "Runtime.executionContextDestroyed" => {
                    let id = ev.params.get("executionContextId").and_then(Value::as_i64);
                    self.contexts.retain(|_, v| Some(*v) != id);
                }
                "Runtime.executionContextsCleared" => self.contexts.clear(),
                _ => topology.push(ev),
            }
        }
        topology
    }
}

/// The page's trackers: index 0 is the page itself, the rest are its out-of-process iframes.
pub struct Frames {
    trackers: Vec<Tracker>,
}

impl Frames {
    pub fn new(page: CdpSession) -> Result<Frames> {
        Ok(Frames { trackers: vec![Tracker::new(page, None)?] })
    }

    /// Picks up events from every session: new contexts, iframes attached or detached.
    pub fn sync(&mut self) -> Result<()> {
        let mut i = 0;
        while i < self.trackers.len() {
            for ev in self.trackers[i].drain() {
                if ev.method == "Target.attachedToTarget" {
                    let frame = ev.params.pointer("/targetInfo/type").and_then(Value::as_str) == Some("iframe");
                    let (Some(sid), true) = (ev.params.get("sessionId").and_then(Value::as_str), frame) else { continue };
                    let Some(frame_id) = ev.params.pointer("/targetInfo/targetId").and_then(Value::as_str) else { continue };
                    let child = CdpSession { conn: self.trackers[i].session.conn.clone(), id: Some(sid.to_owned()) };
                    self.trackers.push(Tracker::new(child, Some(frame_id.to_owned()))?);
                } else if ev.method == "Target.detachedFromTarget" {
                    let Some(sid) = ev.params.get("sessionId").and_then(Value::as_str) else { continue };
                    self.trackers.retain(|t| t.session.id.as_deref() != Some(sid));
                }
            }
            i += 1;
        }
        Ok(())
    }

    /// The realm of the frame `frame_id`, given the realm its iframe element sits in and that element's geometry.
    pub fn realm_of(&self, from: &Realm, frame_id: &str, iframe: Geometry) -> Option<Realm> {
        let offset = (from.offset.0 + iframe.x + iframe.client_left, from.offset.1 + iframe.y + iframe.client_top);
        if let Some(t) = self.trackers.iter().find(|t| t.frame_id.as_deref() == Some(frame_id)) {
            return Some(Realm { session: t.session.clone(), context: None, offset });
        }
        let t = self.trackers.iter().find(|t| t.session.id == from.session.id)?;
        let ctx = *t.contexts.get(frame_id)?;
        Some(Realm { session: from.session.clone(), context: Some(ctx), offset })
    }
}

/// Network activity on the page: requests in flight, and when the last one changed. Drives `networkidle`.
pub struct Net {
    started: Receiver<Event>,
    finished: Receiver<Event>,
    failed: Receiver<Event>,
    inflight: HashSet<String>,
    last_change: Instant,
}

impl Net {
    pub fn new(session: &CdpSession) -> Result<Net> {
        let net = Net {
            started: session.events("Network.requestWillBeSent"),
            finished: session.events("Network.loadingFinished"),
            failed: session.events("Network.loadingFailed"),
            inflight: HashSet::new(),
            last_change: Instant::now(),
        };
        session.call("Network.enable", json!({}))?;
        Ok(net)
    }

    /// True once nothing has been in flight for `quiet`. Events are counted when this is called, so the answer
    /// can only be late, never early: a request that finished during a long gap still gets the full quiet period.
    pub fn idle(&mut self, quiet: Duration) -> bool {
        let mut changed = false;
        for ev in self.started.try_iter() {
            if let Some(id) = ev.params.get("requestId").and_then(Value::as_str) {
                changed |= self.inflight.insert(id.to_owned());
            }
        }
        for ev in self.finished.try_iter().chain(self.failed.try_iter()) {
            if let Some(id) = ev.params.get("requestId").and_then(Value::as_str) {
                changed |= self.inflight.remove(id);
            }
        }
        if changed {
            self.last_change = Instant::now();
        }
        self.inflight.is_empty() && self.last_change.elapsed() >= quiet
    }
}
