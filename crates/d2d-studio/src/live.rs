//! The Live Pages of the open Demos (ADR 0009, TS `live.ts`): each opens in the background, streams as MJPEG to every
//! viewer, freezes while a record job films its Demo, and closes `IDLE_MS` after its last viewer left.
//!
//! Locking: the hub lock is never held across a `LivePage` call. The engine may run `on_frame` / `on_change`
//! callbacks inside such a call, and those callbacks take the hub lock.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use d2d_api::{
    BrowserSourceDTO, Job, JobKind, JobState, KeyPhase, LiveInput, LiveInstance, LivePageView, LiveState, LiveTarget,
    MouseButton, PickVerb, ServerEvent, ViewportDTO,
};
use d2d_http::{body, Conn, HttpError, HttpResult, Response, Router};
use d2d_types::config::{BrowserSource, ProjectConfig, Viewport};
use d2d_types::plan::validate_plan;
use d2d_types::util::{Cancel, Log};
use serde_json::{json, Map, Value};

use crate::engine::{ActOptions, Engine, LiveError, LiveOptions, LivePage, LiveResultOr, Subscription};
use crate::jobs::{Bus, Queue};
use crate::pipelines::{announce, effective, ensure_app, Effective, Env};
use crate::routes::Studio;
use crate::store::{demo_detail, find_demo, read_meta, read_plan, repo_of, require_config, write_meta};
use crate::util::{check_profile_name, first_line, iso_ms, join_url, lock, now, Clock, Fail};

/// A page nobody watches for this long closes.
const IDLE_MS: u64 = 10 * 60_000;
/// How often a waiting viewer checks whether its client has gone.
const POLL: Duration = Duration::from_millis(500);
const BOUNDARY: &str = "d2dlivepage";
/// Opens a multipart/x-mixed-replace stream: the first boundary, which each part's trailing boundary then repeats.
const MJPEG_START: &[u8] = b"--d2dlivepage\r\n";
const VERBS: &str = "click, fill, select, hover, highlight, drag";

static NULL: Value = Value::Null;

/// One JPEG part, closed by the next boundary right away, so a reader can tell the part is whole without waiting for
/// the next frame (the page sends frames only when it changes).
pub fn mjpeg_part(jpeg: &[u8]) -> Vec<u8> {
    let mut part = format!("Content-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n", jpeg.len()).into_bytes();
    part.extend_from_slice(jpeg);
    part.extend_from_slice(format!("\r\n--{BOUNDARY}\r\n").as_bytes());
    part
}

/// One stream viewer. A new frame replaces the one not yet written, so a slow viewer skips frames but always ends on
/// the newest: the page sends frames only when it changes, so a dropped last frame would leave a stale picture.
struct Viewer {
    id: u64,
    slot: Mutex<Slot>,
    ready: Condvar,
}

#[derive(Default)]
struct Slot {
    frame: Option<Arc<Vec<u8>>>,
    ended: bool,
}

impl Viewer {
    fn push(&self, part: Arc<Vec<u8>>) {
        lock(&self.slot).frame = Some(part);
        self.ready.notify_one();
    }

    fn end(&self) {
        lock(&self.slot).ended = true;
        self.ready.notify_one();
    }

    /// The newest part not yet written; `None` once the page closed, the server stops, or the client has gone.
    fn next(&self, conn: &mut Conn) -> Option<Arc<Vec<u8>>> {
        let mut slot = lock(&self.slot);
        loop {
            if let Some(part) = slot.frame.take() {
                return Some(part);
            }
            if slot.ended {
                return None;
            }
            let (guard, _) = self.ready.wait_timeout(slot, POLL).unwrap_or_else(|p| p.into_inner());
            slot = guard;
            if slot.frame.is_none() && (conn.closing() || conn.peer_closed()) {
                return None;
            }
        }
    }
}

/// One open page. `page` and `subs` are set once the engine has opened it.
struct Entry {
    id: u64,
    did: String,
    state: LiveState,
    error: Option<String>,
    url: String,
    viewport: ViewportDTO,
    source: BrowserSourceDTO,
    page: Option<Arc<dyn LivePage>>,
    /// Dropping one unsubscribes, so they live as long as the entry.
    subs: Vec<Subscription>,
    /// The last Pick: what `act` works on.
    target: Option<LiveTarget>,
    /// The newest framed JPEG, sent at once to a viewer that joins.
    last: Option<Arc<Vec<u8>>>,
    viewers: Vec<Arc<Viewer>>,
    /// When the last viewer left (ms); unset while someone watches.
    idle_since: Option<u64>,
}

impl Entry {
    fn opening(id: u64, did: &str, url: String, viewport: ViewportDTO, source: BrowserSourceDTO) -> Self {
        Entry {
            id,
            did: did.to_string(),
            state: LiveState::Opening,
            error: None,
            url,
            viewport,
            source,
            page: None,
            subs: Vec::new(),
            target: None,
            last: None,
            viewers: Vec::new(),
            idle_since: None,
        }
    }
}

/// What a change publishes, copied out so the event is sent without the hub lock.
struct Snap {
    did: String,
    state: LiveState,
    error: Option<String>,
    url: String,
    viewport: ViewportDTO,
    source: BrowserSourceDTO,
    page: Option<Arc<dyn LivePage>>,
}

impl Snap {
    fn view(&self) -> LivePageView {
        LivePageView {
            demo_id: self.did.clone(),
            state: self.state,
            error: self.error.clone(),
            url: self.url.clone(),
            viewport: self.viewport,
            stream_url: format!("/api/live/{}/stream", self.did),
            // `teach` is a page call, so it is read here, outside the hub lock.
            teach: self.page.as_ref().is_some_and(|p| p.teach()),
            source: self.source,
        }
    }
}

fn snap_of(e: &Entry) -> Snap {
    Snap {
        did: e.did.clone(),
        state: e.state,
        error: e.error.clone(),
        url: e.url.clone(),
        viewport: e.viewport,
        source: e.source,
        page: e.page.clone(),
    }
}

fn is_open(state: LiveState) -> bool {
    !matches!(state, LiveState::Closed | LiveState::Error)
}

fn is_idle(e: &Entry, now_ms: u64) -> bool {
    e.viewers.is_empty() && e.idle_since.is_some_and(|since| now_ms.saturating_sub(since) >= IDLE_MS)
}

fn set_idle(e: &mut Entry, now_ms: u64) {
    e.idle_since = if e.viewers.is_empty() { Some(now_ms) } else { None };
}

fn viewport_dto(v: &Viewport) -> ViewportDTO {
    ViewportDTO { width: v.width, height: v.height }
}

fn source_dto(s: &BrowserSource) -> BrowserSourceDTO {
    match s {
        BrowserSource::Launch => BrowserSourceDTO::Launch,
        BrowserSource::Attach => BrowserSourceDTO::Attach,
        BrowserSource::Remote => BrowserSourceDTO::Remote,
    }
}

/// Hands a subscription or page to a helper thread to drop. Dropping one calls into the engine, which a callback must
/// not do, so a callback hands its leftovers off instead.
fn release(subs: Vec<Subscription>, page: Option<Arc<dyn LivePage>>) {
    // If the spawn fails the closure is dropped right here, which is still correct, just on this thread.
    let _ = std::thread::Builder::new().name("live-release".into()).spawn(move || {
        drop(subs);
        drop(page);
    });
}

struct Hub {
    engine: Arc<dyn Engine>,
    env: Arc<Env>,
    bus: Arc<Bus>,
    queue: Arc<Queue>,
    clock: Clock,
    next_id: AtomicU64,
    /// Sorted by Demo id, so the Live Pages menu is stable.
    entries: Mutex<BTreeMap<String, Entry>>,
}

/// The open Live Pages. Cheap to clone; every clone shares one hub.
#[derive(Clone)]
pub struct LiveHub(Arc<Hub>);

impl LiveHub {
    /// `clock` is injected so tests can run the idle timer without waiting.
    pub fn new(engine: Arc<dyn Engine>, env: Arc<Env>, bus: Arc<Bus>, queue: Arc<Queue>, clock: Clock) -> Self {
        let hub = LiveHub(Arc::new(Hub {
            engine,
            env,
            bus,
            queue,
            clock,
            next_id: AtomicU64::new(1),
            entries: Mutex::new(BTreeMap::new()),
        }));
        // Weak: the queue outlives nothing it should keep alive, and the hub must not be kept alive by its listener.
        let weak = Arc::downgrade(&hub.0);
        hub.0.queue.on_change(move |job| {
            if let Some(h) = weak.upgrade() {
                LiveHub(h).job_changed(job);
            }
        });
        hub
    }

    fn id(&self) -> u64 {
        self.0.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn publish(&self, snap: &Snap) {
        self.0.bus.send(&ServerEvent::Live { live: snap.view() });
    }

    /// Every open Live Page, for the Live Pages menu.
    pub fn list(&self) -> Vec<LiveInstance> {
        let rows: Vec<(Snap, usize, Option<u64>)> = {
            let map = lock(&self.0.entries);
            map.values()
                .filter(|e| e.state != LiveState::Closed)
                .map(|e| (snap_of(e), e.viewers.len(), e.idle_since))
                .collect()
        };
        rows.into_iter()
            .map(|(snap, viewers, since)| LiveInstance {
                view: snap.view(),
                viewers: viewers as u32,
                closes_at: since.filter(|_| viewers == 0).map(|s| iso_ms(s + IDLE_MS)),
            })
            .collect()
    }

    /// Opens the Demo's Live Page in the background, or returns the one already open.
    pub fn open(&self, did: &str) -> Result<LivePageView, Fail> {
        if let Some(snap) = self.open_snap(did) {
            return Ok(snap.view());
        }
        let (pid, dir) = find_demo(did)?;
        let repo = repo_of(&pid)?;
        let c = require_config(&repo)?;
        let s = effective(&c, &dir)?;
        let start_path = read_plan(&dir)?.map(|p| p.start_path).unwrap_or_else(|| "/".to_string());
        let id = self.id();
        let made = {
            let mut map = lock(&self.0.entries);
            match map.get(did).filter(|e| is_open(e.state)) {
                Some(e) => Err(snap_of(e)),
                None => {
                    let e = Entry::opening(
                        id,
                        did,
                        join_url(&c.url, &start_path),
                        viewport_dto(&s.session.viewport),
                        source_dto(&s.browser.source),
                    );
                    let snap = snap_of(&e);
                    map.insert(did.to_string(), e);
                    Ok(snap)
                }
            }
        };
        // Someone else opened it between the first check and the insert.
        let snap = match made {
            Err(existing) => return Ok(existing.view()),
            Ok(snap) => snap,
        };
        self.publish(&snap);
        let hub = self.clone();
        let did_owned = did.to_string();
        let spawned = std::thread::Builder::new().name("live-open".into()).spawn(move || {
            hub.run_open(did_owned, id, repo, c, s, start_path);
        });
        if let Err(e) = spawned {
            self.fail_open(did, id, &e.to_string());
        }
        Ok(snap.view())
    }

    fn open_snap(&self, did: &str) -> Option<Snap> {
        let map = lock(&self.0.entries);
        map.get(did).filter(|e| is_open(e.state)).map(snap_of)
    }

    fn run_open(&self, did: String, id: u64, repo: String, c: ProjectConfig, s: Effective, start_path: String) {
        if let Err(e) = self.start_page(&did, id, &repo, &c, &s, &start_path) {
            self.fail_open(&did, id, &e.0);
        }
    }

    /// Asks the engine for the page and wires it up. Runs on the open thread.
    fn start_page(
        &self,
        did: &str,
        id: u64,
        repo: &str,
        c: &ProjectConfig,
        s: &Effective,
        start_path: &str,
    ) -> d2d_types::Result<()> {
        let log: Log = Arc::new(|_: &str| {});
        ensure_app(&self.0.env, repo, c, &log, &Cancel::new())?;
        let page = self.0.engine.open_live_page(&LiveOptions {
            browser: &s.browser,
            session: &s.session,
            base_url: &c.url,
            start_path,
        })?;
        let viewport = viewport_dto(&page.viewport());
        let source = source_dto(&page.source());
        // Subscribing may deliver the current frame at once, so it runs outside the lock.
        let subs = self.subscribe(&*page, did, id);
        let stale = {
            let mut map = lock(&self.0.entries);
            match map.get_mut(did).filter(|e| e.id == id) {
                Some(e) => {
                    e.page = Some(page.clone());
                    e.subs = subs;
                    e.viewport = viewport;
                    e.source = source;
                    None
                }
                // The entry was closed or replaced while the page opened: this page is not wanted.
                None => Some(subs),
            }
        };
        if let Some(subs) = stale {
            let _ = page.close();
            drop(subs);
            return Ok(());
        }
        if self.filming(did) {
            page.freeze(true)?;
        }
        self.changed(did, id);
        self.arm_idle(did, id);
        Ok(())
    }

    /// The open failed: the entry says so, and any page the engine did open is closed.
    fn fail_open(&self, did: &str, id: u64, message: &str) {
        let (snap, page, subs) = {
            let mut map = lock(&self.0.entries);
            let Some(e) = map.get_mut(did).filter(|e| e.id == id) else {
                return;
            };
            e.state = LiveState::Error;
            e.error = Some(first_line(message).to_string());
            (snap_of(e), e.page.take(), std::mem::take(&mut e.subs))
        };
        self.publish(&snap);
        if let Some(p) = page {
            let _ = p.close();
        }
        drop(subs);
    }

    fn subscribe(&self, page: &dyn LivePage, did: &str, id: u64) -> Vec<Subscription> {
        let (w_change, w_frame) = (Arc::downgrade(&self.0), Arc::downgrade(&self.0));
        let (d_change, d_frame) = (did.to_string(), did.to_string());
        vec![
            page.on_change(Box::new(move || {
                if let Some(h) = w_change.upgrade() {
                    LiveHub(h).changed(&d_change, id);
                }
            })),
            page.on_frame(Box::new(move |jpeg: &[u8]| {
                if let Some(h) = w_frame.upgrade() {
                    LiveHub(h).frame(&d_frame, id, jpeg);
                }
            })),
        ]
    }

    fn page_of_entry(&self, did: &str, id: u64) -> Option<Arc<dyn LivePage>> {
        let map = lock(&self.0.entries);
        map.get(did).filter(|e| e.id == id).and_then(|e| e.page.clone())
    }

    /// The engine reported a state or URL change: publish it, and forget the page once it is closed.
    fn changed(&self, did: &str, id: u64) {
        let Some(page) = self.page_of_entry(did, id) else {
            return;
        };
        let (state, url) = (page.state(), page.url());
        let (snap, gone) = {
            let mut map = lock(&self.0.entries);
            let Some(e) = map.get_mut(did).filter(|e| e.id == id) else {
                return;
            };
            e.state = state;
            e.url = url;
            let snap = snap_of(e);
            let gone = if state == LiveState::Closed { map.remove(did) } else { None };
            (snap, gone)
        };
        self.publish(&snap);
        if let Some(e) = gone {
            let Entry { viewers, subs, page, .. } = e;
            for v in &viewers {
                v.end();
            }
            release(subs, page);
        }
    }

    /// A new frame from the engine: keep it as the newest, and hand it to every viewer.
    fn frame(&self, did: &str, id: u64, jpeg: &[u8]) {
        let part = Arc::new(mjpeg_part(jpeg));
        let viewers = {
            let mut map = lock(&self.0.entries);
            let Some(e) = map.get_mut(did).filter(|e| e.id == id) else {
                return;
            };
            e.last = Some(part.clone());
            e.viewers.clone()
        };
        for v in &viewers {
            v.push(part.clone());
        }
    }

    /// A record job films its Demo: the page freezes (stops streaming, refuses input) while it runs.
    fn job_changed(&self, job: &Job) {
        if job.kind != JobKind::Record {
            return;
        }
        let page = {
            let map = lock(&self.0.entries);
            map.get(&job.demo_id).and_then(|e| e.page.clone())
        };
        if let Some(p) = page {
            let _ = p.freeze(job.state == JobState::Running);
        }
    }

    fn filming(&self, did: &str) -> bool {
        self.0
            .queue
            .list()
            .iter()
            .any(|j| j.demo_id == did && j.kind == JobKind::Record && j.state == JobState::Running)
    }

    fn arm_idle(&self, did: &str, id: u64) {
        let now_ms = self.0.clock.now_ms();
        let mut map = lock(&self.0.entries);
        if let Some(e) = map.get_mut(did).filter(|e| e.id == id) {
            set_idle(e, now_ms);
        }
    }

    /// Streams the Demo's Live Page to one viewer until it disconnects.
    pub fn stream(&self, did: &str) -> Result<Response, Fail> {
        let (entry, viewer) = {
            let mut map = lock(&self.0.entries);
            let Some(e) = map.get_mut(did).filter(|e| is_open(e.state)) else {
                return Err(Fail::new(404, "The Live Page is not open"));
            };
            let viewer = Arc::new(Viewer {
                id: self.id(),
                slot: Mutex::new(Slot { frame: e.last.clone(), ended: false }),
                ready: Condvar::new(),
            });
            e.viewers.push(viewer.clone());
            e.idle_since = None;
            (e.id, viewer)
        };
        let leave = Leave { hub: self.clone(), did: did.to_string(), entry, viewer: viewer.id };
        Ok(Response::stream(
            &format!("multipart/x-mixed-replace; boundary={BOUNDARY}"),
            move |conn: &mut Conn| {
                // Dropped when the stream ends, however it ends, so the viewer always leaves the hub.
                let _leave = leave;
                conn.write_all(MJPEG_START)?;
                while let Some(part) = viewer.next(conn) {
                    conn.write_all(&part)?;
                }
                Ok(())
            },
        ))
    }

    fn detach(&self, did: &str, entry: u64, viewer: u64) {
        let now_ms = self.0.clock.now_ms();
        let mut map = lock(&self.0.entries);
        if let Some(e) = map.get_mut(did).filter(|e| e.id == entry) {
            e.viewers.retain(|v| v.id != viewer);
            set_idle(e, now_ms);
        }
    }

    /// The open, ready Live Page of a Demo.
    pub fn page(&self, did: &str) -> Result<Arc<dyn LivePage>, Fail> {
        let map = lock(&self.0.entries);
        match map.get(did) {
            Some(e) if e.state != LiveState::Closed => match &e.page {
                Some(p) => Ok(p.clone()),
                None if e.state == LiveState::Opening => Err(Fail::new(409, "The Live Page is still opening")),
                None => Err(Fail::new(409, "The Live Page is not open")),
            },
            _ => Err(Fail::new(409, "The Live Page is not open")),
        }
    }

    pub fn set_target(&self, did: &str, target: LiveTarget) {
        let mut map = lock(&self.0.entries);
        if let Some(e) = map.get_mut(did) {
            e.target = Some(target);
        }
    }

    pub fn target(&self, did: &str) -> Result<LiveTarget, Fail> {
        let map = lock(&self.0.entries);
        map.get(did)
            .and_then(|e| e.target.clone())
            .ok_or_else(|| Fail::new(409, "Pick an element first"))
    }

    /// Accessibility snapshot of the open Live Page, for Draft Narration; `None` when none is open.
    pub fn snapshot(&self, did: &str) -> Option<String> {
        let page = {
            let map = lock(&self.0.entries);
            map.get(did).filter(|e| e.state != LiveState::Closed).and_then(|e| e.page.clone())
        };
        page.and_then(|p| p.snapshot().ok())
    }

    /// Closes the Demo's Live Page: viewers end, the page closes.
    pub fn close(&self, did: &str) {
        let removed = lock(&self.0.entries).remove(did);
        if let Some(e) = removed {
            self.finish_close(e);
        }
    }

    pub fn close_all(&self) {
        let dids: Vec<String> = lock(&self.0.entries).keys().cloned().collect();
        for did in dids {
            self.close(&did);
        }
    }

    /// Closes every page nobody has watched for `IDLE_MS`. The Studio's reaper calls this about once a second.
    pub fn sweep(&self) {
        let now_ms = self.0.clock.now_ms();
        let idle: Vec<Entry> = {
            let mut map = lock(&self.0.entries);
            let dids: Vec<String> = map.values().filter(|e| is_idle(e, now_ms)).map(|e| e.did.clone()).collect();
            dids.iter().filter_map(|d| map.remove(d)).collect()
        };
        for e in idle {
            self.finish_close(e);
        }
    }

    /// The entry is already out of the map: publish it closed, end its viewers, close its page.
    fn finish_close(&self, mut e: Entry) {
        e.state = LiveState::Closed;
        let snap = snap_of(&e);
        for v in &e.viewers {
            v.end();
        }
        self.publish(&snap);
        if let Some(p) = e.page.take() {
            let _ = p.close();
        }
        e.subs.clear();
    }

    /// Input to the page of the Demo, as the Live Page routes need it.
    fn live_page(&self, did: &str) -> Result<Arc<dyn LivePage>, Fail> {
        self.page(did)
    }
}

/// Ends a viewer's registration when its stream ends, however it ends.
struct Leave {
    hub: LiveHub,
    did: String,
    entry: u64,
    viewer: u64,
}

impl Drop for Leave {
    fn drop(&mut self) {
        self.hub.detach(&self.did, self.entry, self.viewer);
    }
}

fn live<T>(r: LiveResultOr<T>) -> HttpResult<T> {
    r.map_err(|e| match e {
        LiveError::Busy => HttpError::new(409, "The Live Page is busy: filming or replaying"),
        LiveError::Failed(msg) => HttpError::new(422, first_line(&msg)),
    })
}

fn obj(v: &Value) -> HttpResult<&Map<String, Value>> {
    v.as_object().ok_or_else(|| HttpError::bad_request("Expected a JSON object"))
}

fn point(b: &Map<String, Value>) -> HttpResult<(f64, f64)> {
    Ok((body::num(b, "x")?, body::num(b, "y")?))
}

/// The `events` of an input request, checked one by one.
fn live_inputs(v: &Value) -> HttpResult<Vec<LiveInput>> {
    match v.as_array() {
        Some(events) if events.len() <= 500 => {
            events.iter().enumerate().map(|(i, raw)| live_input(i, raw)).collect()
        }
        _ => Err(HttpError::bad_request("\"events\" must be a list of at most 500 input events")),
    }
}

fn live_input(i: usize, raw: &Value) -> HttpResult<LiveInput> {
    let b = obj(raw)?;
    let input = match b.get("type").and_then(Value::as_str) {
        Some("move") => {
            let (x, y) = point(b)?;
            LiveInput::Move { x, y }
        }
        Some("wheel") => {
            let (x, y) = point(b)?;
            LiveInput::Wheel { x, y, dx: body::num(b, "dx")?, dy: body::num(b, "dy")? }
        }
        Some(kind @ ("down" | "up")) => {
            let button = match b.get("button").and_then(Value::as_str) {
                Some("left") => MouseButton::Left,
                Some("middle") => MouseButton::Middle,
                Some("right") => MouseButton::Right,
                _ => {
                    return Err(HttpError::bad_request(format!(
                        "events[{i}]: \"button\" must be left, middle or right"
                    )))
                }
            };
            let (x, y) = point(b)?;
            let click_count = body::int(b, "clickCount")?.clamp(0, i64::from(u32::MAX)) as u32;
            if kind == "down" {
                LiveInput::Down { x, y, button, click_count }
            } else {
                LiveInput::Up { x, y, button, click_count }
            }
        }
        Some("key") => {
            let phase = match b.get("phase").and_then(Value::as_str) {
                Some("down") => KeyPhase::Down,
                Some("up") => KeyPhase::Up,
                _ => return Err(HttpError::bad_request(format!("events[{i}]: \"phase\" must be down or up"))),
            };
            LiveInput::Key { phase, key: body::str(b, "key")?.to_string() }
        }
        Some("text") => LiveInput::Text { text: body::str(b, "text")?.to_string() },
        _ => {
            let kind = b.get("type").map_or_else(|| "undefined".to_string(), Value::to_string);
            return Err(HttpError::bad_request(format!("events[{i}]: unknown input type {kind}")));
        }
    };
    Ok(input)
}

fn verb(s: Option<&str>) -> HttpResult<PickVerb> {
    Ok(match s {
        Some("click") => PickVerb::Click,
        Some("fill") => PickVerb::Fill,
        Some("select") => PickVerb::Select,
        Some("hover") => PickVerb::Hover,
        Some("highlight") => PickVerb::Highlight,
        Some("drag") => PickVerb::Drag,
        _ => return Err(HttpError::bad_request(format!("\"verb\" must be one of {VERBS}"))),
    })
}

/// Mounts the Live Page routes (TS `liveRoutes`) on `r`.
pub fn add_routes(r: &mut Router, s: &Arc<Studio>) {
    let st = s.clone();
    r.get("/api/live", move |_| Ok(Response::ok(&st.live.list())));

    let st = s.clone();
    r.post("/api/live/:did", move |req| Ok(Response::ok(&st.live.open(req.param("did"))?)));

    let st = s.clone();
    r.delete("/api/live/:did", move |req| {
        st.live.close(req.param("did"));
        Ok(Response::ok(&json!({})))
    });

    let st = s.clone();
    r.get("/api/live/:did/stream", move |req| Ok(st.live.stream(req.param("did"))?));

    let st = s.clone();
    r.post("/api/live/:did/input", move |req| {
        let b = req.json_object()?;
        let events = live_inputs(b.get("events").unwrap_or(&NULL))?;
        Ok(Response::ok(&live(st.live.live_page(req.param("did"))?.input(&events))?))
    });

    let st = s.clone();
    r.post("/api/live/:did/choose", move |req| {
        let b = req.json_object()?;
        let value = match b.get("value") {
            Some(Value::String(v)) => v.as_str(),
            _ => return Err(HttpError::bad_request("\"value\" must be a string")),
        };
        Ok(Response::ok(&live(st.live.live_page(req.param("did"))?.choose(value))?))
    });

    let st = s.clone();
    r.post("/api/live/:did/navigate", move |req| {
        let b = req.json_object()?;
        let to = body::str(&b, "to")?.trim();
        Ok(Response::ok(&live(st.live.live_page(req.param("did"))?.navigate(to))?))
    });

    let st = s.clone();
    r.post("/api/live/:did/teach", move |req| {
        let b = req.json_object()?;
        let on = body::boolean(&b, "on")?;
        Ok(Response::ok(&live(st.live.live_page(req.param("did"))?.set_teach(on))?))
    });

    let st = s.clone();
    r.post("/api/live/:did/copy", move |req| {
        let text = live(st.live.live_page(req.param("did"))?.copy_text())?;
        Ok(Response::ok(&json!({ "text": text })))
    });

    let st = s.clone();
    r.post("/api/live/:did/hover", move |req| {
        let (x, y) = point(&req.json_object()?)?;
        Ok(Response::ok(&live(st.live.live_page(req.param("did"))?.hover(x, y))?))
    });

    let st = s.clone();
    r.post("/api/live/:did/pick", move |req| {
        let (x, y) = point(&req.json_object()?)?;
        let did = req.param("did");
        let target = live(st.live.live_page(did)?.pick(x, y))?;
        st.live.set_target(did, target.clone());
        Ok(Response::ok(&target))
    });

    let st = s.clone();
    r.post("/api/live/:did/act", move |req| {
        let b = req.json_object()?;
        let verb = verb(b.get("verb").and_then(Value::as_str))?;
        let value = match b.get("value") {
            None => None,
            Some(Value::String(v)) => Some(v.clone()),
            Some(_) => return Err(HttpError::bad_request("\"value\" must be a string")),
        };
        let did = req.param("did");
        let target = st.live.target(did)?;
        let page = st.live.live_page(did)?;
        let to = match b.get("to") {
            None => None,
            Some(v) => Some(point(obj(v)?)?),
        };
        // A drag's drop point is a pick of its own, so the action knows what it lands on.
        let drop = match to {
            Some((x, y)) => Some(live(page.pick(x, y))?),
            None => None,
        };
        let action = live(page.act(&target, verb, &ActOptions { value, to: drop }))?;
        Ok(Response::ok(&json!({ "action": action, "url": page.url() })))
    });

    let st = s.clone();
    r.post("/api/live/:did/replay", move |req| {
        let b = req.json_object()?;
        let plan = validate_plan(b.get("plan").unwrap_or(&NULL), true)
            .map_err(|e| HttpError::bad_request(first_line(&e.0)))?;
        let step = body::int(&b, "step")?;
        let action = body::int(&b, "action")?;
        if step < -1 || step >= plan.steps.len() as i64 || action < 0 {
            return Err(HttpError::bad_request("No such Step or Action in the Plan"));
        }
        let did = req.param("did");
        live(st.live.live_page(did)?.replay(&plan, step as i32, action as usize))?;
        Ok(Response::ok(&st.live.open(did)?))
    });

    let st = s.clone();
    r.post("/api/live/:did/auth-profile", move |req| {
        let b = req.json_object()?;
        let name = body::str(&b, "name")?.trim().to_string();
        check_profile_name(&name).map_err(|e| HttpError::bad_request(e.0))?;
        let did = req.param("did");
        live(st.live.live_page(did)?.save_auth_profile(&name))?;
        let (pid, dir) = find_demo(did)?;
        let mut meta = read_meta(&dir)?;
        meta.auth_profile = Some(name);
        meta.updated_at = now();
        write_meta(&dir, &meta)?;
        let repo = repo_of(&pid)?;
        announce(&st.env, &pid, &repo, &dir)?;
        Ok(Response::ok(&demo_detail(&pid, &dir, || st.engine.default_planner())?))
    });
}
