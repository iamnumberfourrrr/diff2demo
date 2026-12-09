//! The Live Page: one tab that Studio drives and streams to the author. Port of `packages/core/src/live/page.ts`.
//!
//! Every operation holds the `inner` lock for its whole run, so requests keep the order they arrived in. Event handlers
//! take only `shared`, so a handler never waits behind an operation. Frame and change subscribers run on the thread that
//! raised the event; they must not call back into the Live Page synchronously (hand the work to a channel instead).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use d2d_api::live::{KeyPhase, LiveChoose, LiveInput, LiveResult, LiveState, LiveTarget, MouseButton, PickVerb, TargetKind};
use d2d_cdp::actor::{ActionError, Actor, ActorOptions};
use d2d_cdp::browser::{self, Session, SessionOptions};
use d2d_cdp::cdp::{Conn, Scope, wait_until};
use d2d_cdp::input::MouseButton as CdpButton;
use d2d_cdp::page::Page as CdpPage;
use d2d_cdp::{auth, js, locate};
use d2d_studio::engine::{ActOptions, LiveError, LiveOptions, LivePage, LiveResultOr, Subscription};
use d2d_studio::util::join_url;
use d2d_types::config::{BrowserSource, Viewport};
use d2d_types::plan::{Action, Plan, actions_before};
use d2d_types::user::auth_profile_path;
use d2d_types::util::{Cancel, base64_decode, now_millis};
use d2d_types::{Error, Result, err};
use serde_json::{Value, json};

use crate::target;
use crate::teach::{NetworkWatch, Teacher};

/// Frames are at most this many device px per CSS px: sharp enough to read, light enough to stream.
const MAX_FRAME_SCALE: f64 = 1.5;
/// A press and release further apart than this is a drag, taught as one when it lands on another element.
const CLICK_SLOP: f64 = 5.0;
/// A navigation that never reaches `load` is reported, not waited on forever.
const NAV_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a popup gets to reach a real URL before it is dropped.
const POPUP_WAIT: Duration = Duration::from_secs(5);
const POPUP_POLL: Duration = Duration::from_millis(100);
/// How long `choose` waits for the dropdown it was asked about to exist.
const SELECT_WAIT: Duration = Duration::from_secs(3);

type FrameCb = Arc<dyn Fn(&[u8]) + Send + Sync>;
type ChangeCb = Arc<dyn Fn() + Send + Sync>;

/// Opens the Live Page for `o`: the browser session, then the start path, then the handlers and the frame stream.
/// When the start path does not open, the session is dropped (closing the tab) and the error names the path.
pub fn open_live_page(o: &LiveOptions) -> Result<Arc<dyn LivePage>> {
    // Attach uses the author's own Chrome and its sign-in, so a profile would be ignored; it is not loaded either.
    let auth = match o.session.auth_profile.as_deref() {
        Some(name) if !matches!(o.browser.source, BrowserSource::Attach) => Some(auth::load_profile(name)?),
        _ => None,
    };
    let viewport = o.session.viewport;
    let session = browser::open_session(o.browser, SessionOptions { viewport, auth, device: o.session.device, ..SessionOptions::default() })?;
    if let Err(e) = session.page.goto(&join_url(o.base_url, o.start_path)) {
        return Err(err!("Cannot open {}: {}", o.start_path, first_line(&e.0)));
    }
    let url = session.page.url().unwrap_or_default();
    let dpr = session.dpr;
    let net = NetworkWatch::new(now_millis);
    let live = Arc::new(Live {
        shared: Arc::new(Shared::new(url, net.clone())),
        viewport,
        source: o.browser.source,
        base_url: o.base_url.to_owned(),
        dpr,
        cancel: Cancel::new(),
        inner: Mutex::new(Inner {
            session: Some(session),
            teach: Teaching {
                teacher: Teacher::new(net),
                choosing: None,
                chosen: None,
                swallow_up: false,
                down: None,
            },
        }),
    });
    live.start()?;
    let page: Arc<dyn LivePage> = live;
    Ok(page)
}

/// What the Live Page holds for one open tab. Dropping `session` closes the tab, and Chrome when it launched it.
struct Inner {
    session: Option<Session>,
    teach: Teaching,
}

/// Teach state: the pending `<select>` choice, the press being taught and the recorder.
struct Teaching {
    teacher: Teacher,
    /// A native `<select>` the author pressed, waiting for `choose`.
    choosing: Option<LiveTarget>,
    /// The choice the Studio shows for `choosing`, handed out with the next result.
    chosen: Option<LiveChoose>,
    /// The press of a `<select>` was not sent to the page, so neither is its release.
    swallow_up: bool,
    /// The press being taught, so its release can be taught as a click, a double click or a drag.
    down: Option<Down>,
}

struct Down {
    x: f64,
    y: f64,
    target: Option<LiveTarget>,
}

/// State the event handlers update without taking the operation lock.
struct Shared {
    state: Mutex<LiveState>,
    /// Last known URL, updated by navigation handlers so `url()` never waits for an operation.
    url: Mutex<String>,
    teach: AtomicBool,
    /// The last frame, handed to a subscriber that arrives between frames.
    last: Mutex<Option<Arc<[u8]>>>,
    frames: Mutex<Vec<(u64, FrameCb)>>,
    changes: Mutex<Vec<(u64, ChangeCb)>>,
    next_sub: AtomicU64,
    net: NetworkWatch,
}

impl Shared {
    fn new(url: String, net: NetworkWatch) -> Self {
        Shared {
            state: Mutex::new(LiveState::Live),
            url: Mutex::new(url),
            teach: AtomicBool::new(false),
            last: Mutex::new(None),
            frames: Mutex::new(Vec::new()),
            changes: Mutex::new(Vec::new()),
            next_sub: AtomicU64::new(0),
            net,
        }
    }

    fn state(&self) -> LiveState {
        *lock(&self.state)
    }

    /// Sets the state and returns the one it replaced.
    fn set_state(&self, state: LiveState) -> LiveState {
        std::mem::replace(&mut *lock(&self.state), state)
    }

    fn url(&self) -> String {
        lock(&self.url).clone()
    }

    fn set_url(&self, url: String) {
        *lock(&self.url) = url;
    }

    fn next_id(&self) -> u64 {
        self.next_sub.fetch_add(1, Ordering::Relaxed)
    }

    /// Calls every change subscriber. The list is copied first so a subscriber may subscribe or drop itself.
    fn changed(&self) {
        let subs: Vec<ChangeCb> = lock(&self.changes).iter().map(|(_, f)| f.clone()).collect();
        for f in subs {
            f();
        }
    }

    fn publish_frame(&self, jpeg: Arc<[u8]>) {
        *lock(&self.last) = Some(jpeg.clone());
        let subs: Vec<FrameCb> = lock(&self.frames).iter().map(|(_, f)| f.clone()).collect();
        for f in subs {
            let bytes: &[u8] = &jpeg;
            f(bytes);
        }
    }
}

/// A Live Page. Operations lock `inner`; handlers lock only the fields of `shared`.
struct Live {
    shared: Arc<Shared>,
    viewport: Viewport,
    source: BrowserSource,
    base_url: String,
    /// Device pixels per CSS pixel of the captured frames.
    dpr: f64,
    /// Set by `close`, so an operation in flight (a replay, a choose) stops at its next Action.
    cancel: Cancel,
    inner: Mutex<Inner>,
}

impl Live {
    /// Registers the handlers that keep the state, frames and URL current, enables the Network and target events, and
    /// starts the screencast. Handlers hold a `Weak` to the Live Page, so the tab's own event handlers never keep it alive.
    fn start(self: &Arc<Self>) -> Result<()> {
        let weak = Arc::downgrade(self);
        let inner = lock(&self.inner);
        let session = session_of(&inner.session)?;
        let page = &session.page;
        let shared = &self.shared;

        let sh = shared.clone();
        page.on_navigated(move |url| {
            sh.set_url(url.to_owned());
            sh.changed();
        });
        let sh = shared.clone();
        page.session.on("Page.navigatedWithinDocument", move |_, ev| {
            if let Some(url) = ev.params["url"].as_str() {
                sh.set_url(url.to_owned());
                sh.changed();
            }
        });
        let sh = shared.clone();
        page.session.on("Page.screencastFrame", move |conn, ev| {
            let sid = ev.params["sessionId"].clone();
            conn.fire(ev.session_id.as_deref(), "Page.screencastFrameAck", json!({ "sessionId": sid }));
            if let Some(jpeg) = ev.params["data"].as_str().and_then(base64_decode) {
                sh.publish_frame(jpeg.into());
            }
        });

        let (started, finished, failed) = (shared.net.clone(), shared.net.clone(), shared.net.clone());
        page.session.on("Network.requestWillBeSent", move |_, _| started.request_started());
        page.session.on("Network.loadingFinished", move |_, _| finished.request_ended());
        page.session.on("Network.loadingFailed", move |_, _| failed.request_ended());
        page.session.call("Network.enable", json!({}))?;

        let tid = page.target_id.clone();
        let opener = tid.clone();
        let popups = weak.clone();
        session.conn.on(Scope::Browser, Some("Target.targetCreated"), move |conn, ev| {
            let info = &ev.params["targetInfo"];
            if info["openerId"].as_str() != Some(opener.as_str()) || info["type"].as_str() != Some("page") {
                return;
            }
            let Some(popup) = info["targetId"].as_str() else { return };
            let (conn, live, popup) = (conn.clone(), popups.clone(), popup.to_owned());
            let _ = std::thread::Builder::new().spawn(move || adopt_popup(conn, live, popup));
        });
        let sh = shared.clone();
        let gone = tid;
        session.conn.on(Scope::Browser, Some("Target.targetDestroyed"), move |_, ev| {
            if ev.params["targetId"].as_str() == Some(gone.as_str()) {
                let prev = sh.set_state(LiveState::Closed);
                if prev != LiveState::Closed {
                    sh.changed();
                }
            }
        });
        session.conn.browser().call("Target.setDiscoverTargets", json!({ "discover": true }))?;

        stream(page, true, self.viewport, self.dpr)
    }

    /// Refuses unless the page is live, or always when `any_state` (freeze, snapshot, auth save).
    fn check(&self, any_state: bool) -> LiveResultOr<()> {
        if any_state || self.shared.state() == LiveState::Live {
            Ok(())
        } else {
            Err(LiveError::Busy)
        }
    }

    /// Runs `f` under the operation lock. Refuses before waiting and again after taking the lock, since the state can
    /// change while waiting.
    fn run<T>(&self, any_state: bool, f: impl FnOnce(&mut Inner) -> Result<T>) -> LiveResultOr<T> {
        self.check(any_state)?;
        let mut inner = lock(&self.inner);
        self.check(any_state)?;
        f(&mut inner).map_err(LiveError::from)
    }

    fn actor_options(&self) -> ActorOptions {
        ActorOptions { cancel: self.cancel.clone(), ..ActorOptions::new(self.viewport, self.base_url.clone()) }
    }
}

impl LivePage for Live {
    fn viewport(&self) -> Viewport {
        self.viewport
    }

    fn source(&self) -> BrowserSource {
        self.source
    }

    fn state(&self) -> LiveState {
        self.shared.state()
    }

    fn teach(&self) -> bool {
        self.shared.teach.load(Ordering::SeqCst)
    }

    /// The URL as the last navigation handler saw it. The trait is synchronous and must not wait behind an operation.
    fn url(&self) -> String {
        self.shared.url()
    }

    fn on_frame(&self, cb: Box<dyn Fn(&[u8]) + Send + Sync>) -> Subscription {
        let cb: FrameCb = Arc::from(cb);
        let id = self.shared.next_id();
        lock(&self.shared.frames).push((id, cb.clone()));
        let last = lock(&self.shared.last).clone();
        if let Some(jpeg) = last {
            let bytes: &[u8] = &jpeg;
            cb(bytes);
        }
        let shared = self.shared.clone();
        Subscription::new(move || {
            lock(&shared.frames).retain(|(i, _)| *i != id);
        })
    }

    /// Change subscribers are not called on subscribe: they are told when something changed.
    fn on_change(&self, cb: Box<dyn Fn() + Send + Sync>) -> Subscription {
        let cb: ChangeCb = Arc::from(cb);
        let id = self.shared.next_id();
        lock(&self.shared.changes).push((id, cb));
        let shared = self.shared.clone();
        Subscription::new(move || {
            lock(&shared.changes).retain(|(i, _)| *i != id);
        })
    }

    fn input(&self, events: &[LiveInput]) -> LiveResultOr<LiveResult> {
        self.run(false, |i| {
            let Inner { session, teach } = i;
            let page = page_of(session)?;
            for e in events {
                apply(page, teach, e)?;
            }
            Ok(take_result(session, &self.shared, teach))
        })
    }

    fn choose(&self, value: &str) -> LiveResultOr<LiveResult> {
        self.run(false, |i| {
            let Inner { session, teach } = i;
            let Some(target) = teach.choosing.take() else {
                return Err(err!("No dropdown is waiting for a choice"));
            };
            let page = page_of(session)?;
            let Some(found) = wait_until(SELECT_WAIT, || locate::locate(page, &target.selector).ok().flatten()) else {
                return Err(err!("Timed out waiting for {}", target.selector));
            };
            found.realm.eval(&js::act_expr("select", found.index, Some(value)))?;
            if teach.teacher.on {
                teach.teacher.select(&target, value);
            }
            Ok(take_result(session, &self.shared, teach))
        })
    }

    fn navigate(&self, to: &str) -> LiveResultOr<LiveResult> {
        self.run(false, |i| {
            let Inner { session, teach } = i;
            let page = page_of(session)?;
            if teach.teacher.on {
                flush(page, &mut teach.teacher);
            }
            let outcome = match to {
                "back" => history_step(page, -1),
                "forward" => history_step(page, 1),
                "reload" => navigate_and_wait(page, "Reload", "Page.reload", json!({})),
                _ => {
                    let url = if is_absolute(to) { to.to_owned() } else { join_url(&self.base_url, to) };
                    page.goto(&url)
                }
            };
            outcome.map_err(|e| err!("Cannot open {to}: {}", first_line(&e.0)))?;
            if teach.teacher.on && to != "reload" {
                let here = page.url().unwrap_or_default();
                teach.teacher.goto(&goto_path(&here, &self.base_url));
            }
            Ok(take_result(session, &self.shared, teach))
        })
    }

    fn set_teach(&self, on: bool) -> LiveResultOr<LiveResult> {
        self.run(false, |i| {
            let Inner { session, teach } = i;
            if teach.teacher.on && !on {
                flush(page_of(session)?, &mut teach.teacher);
            }
            let out = take_result(session, &self.shared, teach);
            teach.teacher.reset();
            teach.teacher.on = on;
            self.shared.teach.store(on, Ordering::SeqCst);
            self.shared.changed();
            Ok(out)
        })
    }

    fn hover(&self, x: f64, y: f64) -> LiveResultOr<Option<LiveTarget>> {
        self.run(false, |i| target::hover_target(page_of(&i.session)?, x, y))
    }

    fn pick(&self, x: f64, y: f64) -> LiveResultOr<LiveTarget> {
        self.run(false, |i| target::pick_target(page_of(&i.session)?, x, y, None))
    }

    fn copy_text(&self) -> LiveResultOr<String> {
        self.run(false, |i| target::copy_text(page_of(&i.session)?))
    }

    fn act(&self, target: &LiveTarget, verb: PickVerb, o: &ActOptions) -> LiveResultOr<Action> {
        self.run(false, |i| {
            let selector = target.selector.clone();
            let fingerprint = Some(target.fingerprint.clone());
            let a = match verb {
                PickVerb::Click => Action::Click { selector, fingerprint, at: None, wait_for: None, modifiers: None, double: None },
                PickVerb::Fill => Action::Fill {
                    selector,
                    value: o.value.clone().unwrap_or_default(),
                    fingerprint,
                    at: None,
                    wait_for: None,
                },
                PickVerb::Select => {
                    let Some(value) = o.value.clone() else {
                        return Err(err!("Choose an option first"));
                    };
                    Action::Select { selector, value, fingerprint, at: None, wait_for: None }
                }
                PickVerb::Drag => {
                    let Some(to) = o.to.as_ref() else {
                        return Err(err!("Pick where to drop it first"));
                    };
                    Action::Drag {
                        selector,
                        to: to.selector.clone(),
                        to_fingerprint: Some(to.fingerprint.clone()),
                        to_at: None,
                        fingerprint,
                        at: None,
                        wait_for: None,
                    }
                }
                PickVerb::Hover => Action::Hover { selector, fingerprint, at: None, wait_for: None },
                PickVerb::Highlight => Action::Highlight { selector, fingerprint, at: None, wait_for: None },
            };
            Actor::new(page_of(&i.session)?, self.actor_options()).perform(&a)?;
            Ok(a)
        })
    }

    /// Plays the plan's setup and steps up to `action` on this page, showing the `replaying` state meanwhile. Teach
    /// state is reset, since the replay's own Actions are not what the author did.
    fn replay(&self, plan: &Plan, step: i32, action: usize) -> LiveResultOr<()> {
        self.run(false, |i| {
            self.shared.set_state(LiveState::Replaying);
            self.shared.changed();
            i.teach.teacher.reset();
            i.teach.choosing = None;
            let out = match page_of(&i.session) {
                Ok(page) => replay_actions(page, self.actor_options(), plan, i64::from(step), action).map_err(
                    |(at, e)| err!("Replay stopped at {at}: {}", first_line(&e.to_string())),
                ),
                Err(e) => Err(e),
            };
            if self.shared.state() == LiveState::Replaying {
                self.shared.set_state(LiveState::Live);
            }
            self.shared.changed();
            out
        })
    }

    fn snapshot(&self) -> Result<String> {
        plain(self.run(true, |i| Ok(locate::observe(page_of(&i.session)?, None))))
    }

    /// Writes the page's sign-in to the Auth Profile `name`. A tab in the author's own Chrome has no sign-in of ours.
    fn save_auth_profile(&self, name: &str) -> LiveResultOr<()> {
        if matches!(self.source, BrowserSource::Attach) {
            return Err(LiveError::Failed(
                "The Live Page is a tab in your own Chrome, which keeps its own sign-in; there is nothing to save".to_owned(),
            ));
        }
        let file = auth_profile_path(name).map_err(LiveError::from)?;
        self.run(true, |i| session_of(&i.session)?.save_state(&file))
    }

    /// Stops or restarts the frame stream. A frozen page keeps its state and accepts no input.
    fn freeze(&self, on: bool) -> Result<()> {
        plain(self.run(true, |i| {
            let state = self.shared.state();
            if state == LiveState::Closed || on == (state == LiveState::Frozen) {
                return Ok(());
            }
            stream(page_of(&i.session)?, !on, self.viewport, self.dpr)?;
            self.shared.set_state(if on { LiveState::Frozen } else { LiveState::Live });
            self.shared.changed();
            Ok(())
        }))
    }

    /// Closes the tab. Cancels an operation in flight first, so the lock is free soon. Always drops the session, even
    /// when the browser closed the page first, so a closed Live Page never keeps Chrome running.
    fn close(&self) -> Result<()> {
        self.cancel.cancel();
        let prev = self.shared.set_state(LiveState::Closed);
        lock(&self.shared.frames).clear();
        let session = lock(&self.inner).session.take();
        drop(session);
        if prev != LiveState::Closed {
            self.shared.changed();
        }
        lock(&self.shared.changes).clear();
        Ok(())
    }
}

/// Brings a popup into this tab, as filming does: a link that opens a window opens here instead. Runs on its own thread,
/// since the browser's events arrive on the connection's reader thread and must not wait for a page call.
fn adopt_popup(conn: Conn, live: Weak<Live>, popup: String) {
    let browser = conn.browser();
    let deadline = Instant::now() + POPUP_WAIT;
    let url = loop {
        let url = browser
            .call("Target.getTargetInfo", json!({ "targetId": popup }))
            .ok()
            .and_then(|v| v["targetInfo"]["url"].as_str().map(str::to_owned))
            .unwrap_or_default();
        if (!url.is_empty() && url != "about:blank") || Instant::now() >= deadline {
            break url;
        }
        std::thread::sleep(POPUP_POLL);
    };
    let _ = browser.call("Target.closeTarget", json!({ "targetId": popup }));
    if url.is_empty() || url == "about:blank" {
        return;
    }
    if let Some(live) = live.upgrade() {
        let _ = live.run(false, |i| page_of(&i.session)?.goto(&url));
    }
}

/// Applies one forwarded input event. Teach observes the event as the page receives it, so it runs in this order.
fn apply(page: &CdpPage, t: &mut Teaching, e: &LiveInput) -> Result<()> {
    match e {
        LiveInput::Move { x, y } => page.mouse_move(*x, *y),
        LiveInput::Wheel { x, y, dx, dy } => {
            page.mouse_move(*x, *y)?;
            if t.teacher.on {
                flush(page, &mut t.teacher);
                t.teacher.scroll(*dy);
            }
            page.wheel(*dx, *dy)
        }
        LiveInput::Text { text } => {
            typing_starts(page, &mut t.teacher);
            page.insert_text(text)
        }
        LiveInput::Down { x, y, button, click_count } => press(page, t, *x, *y, *button, *click_count),
        LiveInput::Up { x, y, button, click_count } => release(page, t, *x, *y, *button, *click_count),
        LiveInput::Key { phase, key } => key_event(page, t, *phase, key),
    }
}

fn press(page: &CdpPage, t: &mut Teaching, x: f64, y: f64, button: MouseButton, clicks: u32) -> Result<()> {
    let left = button == MouseButton::Left;
    if left && press_select(page, t, x, y)? {
        return Ok(());
    }
    if t.teacher.on && left {
        let target = target::pick_target(page, x, y, None).ok();
        match &target {
            Some(hit) if hit.kind == TargetKind::Text => focus(page, &mut t.teacher, hit),
            _ => flush(page, &mut t.teacher),
        }
        t.down = Some(Down { x, y, target });
    }
    page.mouse_move(x, y)?;
    page.mouse_down(cdp_button(button), clicks)
}

fn release(page: &CdpPage, t: &mut Teaching, x: f64, y: f64, button: MouseButton, clicks: u32) -> Result<()> {
    if std::mem::take(&mut t.swallow_up) {
        return Ok(());
    }
    let down = t.down.take();
    let left = button == MouseButton::Left;
    let still = down.as_ref().is_some_and(|d| (x - d.x).hypot(y - d.y) <= CLICK_SLOP);
    let dropped = match &down {
        Some(Down { target: Some(from), .. }) if t.teacher.on && left && !still && from.kind == TargetKind::Other => {
            target::drop_target(page, from, x, y)
        }
        _ => None,
    };
    page.mouse_move(x, y)?;
    page.mouse_up(cdp_button(button), clicks)?;
    if !t.teacher.on || !left {
        return Ok(());
    }
    let Some(from) = down.and_then(|d| d.target).filter(|h| h.kind == TargetKind::Other) else {
        return Ok(());
    };
    if still && clicks == 1 {
        t.teacher.click(&from);
    } else if still && clicks == 2 {
        t.teacher.double_click(&from);
    } else if let Some(to) = dropped
        && !selected_text(page)
    {
        t.teacher.drag(&from, &to);
    }
    Ok(())
}

/// A press on a native `<select>` opens a popup the page's frames cannot show, so the Studio shows its options instead.
/// Returns true when the press was taken for that; the press and its release are then not sent to the page.
fn press_select(page: &CdpPage, t: &mut Teaching, x: f64, y: f64) -> Result<bool> {
    let probe = target::hover_target(page, x, y)?;
    if probe.map(|p| p.kind) != Some(TargetKind::Select) {
        return Ok(false);
    }
    let Ok(target) = target::pick_target(page, x, y, None) else {
        return Ok(false);
    };
    if t.teacher.on {
        flush(page, &mut t.teacher);
    }
    t.chosen = Some(LiveChoose { rect: target.rect, options: target.options.clone().unwrap_or_default() });
    t.choosing = Some(target);
    t.swallow_up = true;
    Ok(true)
}

fn key_event(page: &CdpPage, t: &mut Teaching, phase: KeyPhase, key: &str) -> Result<()> {
    match phase {
        KeyPhase::Up => {
            t.teacher.key_up(key);
            let _ = page.key_up(key);
        }
        KeyPhase::Down => {
            let combo = t.teacher.key_down(key);
            if combo.is_none() && key.encode_utf16().count() == 1 {
                typing_starts(page, &mut t.teacher);
            }
            let field = t.teacher.pending_target().cloned();
            let taught = t.teacher.on && combo.is_some();
            if taught {
                flush(page, &mut t.teacher);
            }
            let _ = page.key_down(key);
            if let Some(c) = combo.as_deref().filter(|_| taught) {
                t.teacher.press(c, field.as_ref().map(|f| f.selector.as_str()), field.as_ref());
            }
        }
    }
    Ok(())
}

/// Typing into a field reached by the keyboard (Tab, a shortcut that focuses a search box) is taught like a clicked one.
fn typing_starts(page: &CdpPage, teacher: &mut Teacher) {
    if !teacher.on || teacher.pending_target().is_some() {
        return;
    }
    if let Some(target) = target::focused_target(page)
        && target.kind == TargetKind::Text
    {
        focus(page, teacher, &target);
    }
}

fn focus(page: &CdpPage, teacher: &mut Teacher, target: &LiveTarget) {
    let read = |sel: &str| target::field_value(page, sel);
    teacher.focus(target, &read);
}

fn flush(page: &CdpPage, teacher: &mut Teacher) {
    let read = |sel: &str| target::field_value(page, sel);
    teacher.flush(&read);
}

/// Whether the author's press-and-move selected text, rather than dragged an element. Reads the top page only.
fn selected_text(page: &CdpPage) -> bool {
    matches!(page.top().eval("(getSelection() ? getSelection().toString() : '').trim() !== ''"), Ok(Value::Bool(true)))
}

fn cdp_button(button: MouseButton) -> CdpButton {
    match button {
        MouseButton::Left => CdpButton::Left,
        MouseButton::Middle => CdpButton::Middle,
        MouseButton::Right => CdpButton::Right,
    }
}

/// Sends a frame stream on or off. A frame is at most `MAX_FRAME_SCALE` device px per CSS px, so a retina page streams
/// sharp frames without the full device resolution.
fn stream(page: &CdpPage, on: bool, viewport: Viewport, dpr: f64) -> Result<()> {
    if !on {
        let _ = page.session.call("Page.stopScreencast", json!({}));
        return Ok(());
    }
    let scale = dpr.min(MAX_FRAME_SCALE);
    page.session.call(
        "Page.startScreencast",
        json!({
            "format": "jpeg",
            "quality": 70,
            "everyNthFrame": 1,
            "maxWidth": (f64::from(viewport.width) * scale).round() as u32,
            "maxHeight": (f64::from(viewport.height) * scale).round() as u32,
        }),
    )?;
    Ok(())
}

fn take_result(session: &Option<Session>, shared: &Shared, teach: &mut Teaching) -> LiveResult {
    let url = page_of(session).and_then(|p| p.url()).unwrap_or_else(|_| shared.url());
    LiveResult { url, taught: teach.teacher.take(), choose: teach.chosen.take() }
}

fn session_of(session: &Option<Session>) -> Result<&Session> {
    session.as_ref().ok_or_else(|| err!("The Live Page is closed"))
}

fn page_of(session: &Option<Session>) -> Result<&CdpPage> {
    Ok(&session_of(session)?.page)
}

/// Maps the operation's refusal to the error text the Studio shows. `Busy` cannot happen for the calls that use
/// `any_state`, so it is reported as closed.
fn plain<T>(r: LiveResultOr<T>) -> Result<T> {
    r.map_err(|e| match e {
        LiveError::Busy => err!("The Live Page is closed"),
        LiveError::Failed(message) => Error::new(message),
    })
}

fn first_line(message: &str) -> &str {
    message.lines().next().unwrap_or_default()
}

/// `/^[a-z][\w+.-]*:/i`: a URL with a scheme, as opposed to a path.
fn is_absolute(to: &str) -> bool {
    let mut chars = to.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    for c in chars {
        if c == ':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '.' | '-')) {
            return false;
        }
    }
    false
}

/// The end of `scheme://host[:port]`, as a byte index of `url`.
fn origin_end(url: &str) -> Option<usize> {
    let after = url.find("://")? + 3;
    Some(url[after..].find(['/', '?', '#']).map_or(url.len(), |e| after + e))
}

/// Where Teach sends `goto`: the path when the page is on the Target App's origin, else the whole URL. The origin test
/// compares text (scheme, host and port, ignoring case) where TS used `new URL(...).origin`.
pub(crate) fn goto_path(url: &str, base: &str) -> String {
    let same_origin = match (origin_end(url), origin_end(base)) {
        (Some(end), Some(base_end)) => url[..end].eq_ignore_ascii_case(&base[..base_end]),
        _ => false,
    };
    if !same_origin {
        return url.to_owned();
    }
    let rest = &url[origin_end(url).unwrap_or(url.len())..];
    if rest.is_empty() { "/".to_owned() } else { rest.to_owned() }
}

/// Moves one entry back (-1) or forward (1) in the page's history. Nothing to move to is not an error, as in TS.
fn history_step(page: &CdpPage, delta: i64) -> Result<()> {
    let history = page.session.call("Page.getNavigationHistory", json!({}))?;
    let Some(current) = history["currentIndex"].as_i64() else {
        return Err(err!("Chrome gave no navigation history"));
    };
    let entry = usize::try_from(current + delta).ok().and_then(|n| history["entries"].get(n));
    let Some(entry) = entry else {
        return Ok(());
    };
    navigate_and_wait(page, "Navigation", "Page.navigateToHistoryEntry", json!({ "entryId": entry["id"] }))
}

/// Runs a navigation command and waits for the page to finish loading. A same-document change (pushState, a fragment)
/// has no load event, so it counts as finished too.
fn navigate_and_wait(page: &CdpPage, what: &str, method: &str, params: Value) -> Result<()> {
    let loaded = page.session.events("Page.loadEventFired");
    let within = page.session.events("Page.navigatedWithinDocument");
    let reply = page.session.call_timeout(method, params, NAV_TIMEOUT)?;
    if let Some(text) = reply["errorText"].as_str() {
        return Err(err!("{text}"));
    }
    let done = wait_until(NAV_TIMEOUT, || loaded.try_recv().ok().or_else(|| within.try_recv().ok()));
    done.map(|_| ()).ok_or_else(|| err!("{what} did not finish loading within 30s"))
}

/// Where each Action of `actions_before` sits, for error messages (`Setup, Action 1`, `Step 2, Action 3`).
fn positions_before(plan: &Plan, step: i64, action: usize) -> Vec<String> {
    let setup = plan.setup.as_deref().unwrap_or(&[]);
    let setup_n = if step < 0 { action.min(setup.len()) } else { setup.len() };
    let mut out: Vec<String> = (1..=setup_n).map(|j| format!("Setup, Action {j}")).collect();
    if step < 0 {
        return out;
    }
    let last = usize::try_from(step).unwrap_or(0);
    for (i, s) in plan.steps.iter().enumerate().take(last + 1) {
        let n = if i == last { action.min(s.actions.len()) } else { s.actions.len() };
        out.extend((1..=n).map(|j| format!("Step {}, Action {j}", i + 1)));
    }
    out
}

/// Replays the setup and the steps before `action` on `page`. On failure returns where it stopped and the error, so the
/// caller can say where (`Replay stopped at Step 1, Action 2`).
fn replay_actions(
    page: &CdpPage,
    o: ActorOptions,
    plan: &Plan,
    step: i64,
    action: usize,
) -> std::result::Result<(), (String, ActionError)> {
    let mut actor = Actor::new(page, o);
    actor.perform(&Action::Goto { path: plan.start_path.clone() }).map_err(|e| ("the start path".to_owned(), e))?;
    let labels = positions_before(plan, step, action);
    for (i, a) in actions_before(plan, step, action).iter().enumerate() {
        let at = labels.get(i).cloned().unwrap_or_else(|| format!("Action {}", i + 1));
        actor.perform(a).map_err(|e| (at, e))?;
    }
    Ok(())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A handler that panicked leaves the data as it was before the panic; the Live Page keeps working rather than
    // poisoning every later call.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2d_types::plan::Step;

    fn goto(path: &str) -> Action {
        Action::Goto { path: path.into() }
    }

    fn plan(setup: usize, steps: &[usize]) -> Plan {
        let mut p = Plan::new("t", "/");
        p.setup = Some((0..setup).map(|_| goto("/s")).collect());
        p.steps = steps
            .iter()
            .map(|&n| Step { narration: String::new(), actions: (0..n).map(|_| goto("/a")).collect() })
            .collect();
        p
    }

    #[test]
    fn positions_label_setup_then_steps_up_to_the_action() {
        let p = plan(2, &[3, 2]);
        assert_eq!(
            positions_before(&p, 1, 1),
            ["Setup, Action 1", "Setup, Action 2", "Step 1, Action 1", "Step 1, Action 2", "Step 1, Action 3", "Step 2, Action 1"]
        );
        assert_eq!(positions_before(&p, -1, 1), ["Setup, Action 1"]);
        assert_eq!(positions_before(&p, -1, 0), Vec::<String>::new());
        assert_eq!(positions_before(&p, 0, 0).len(), 2);
    }

    #[test]
    fn labels_match_actions_before() {
        let p = plan(2, &[3, 2]);
        for step in -1..2 {
            for action in 0..3 {
                assert_eq!(
                    positions_before(&p, step, action).len(),
                    actions_before(&p, step, action).len(),
                    "step {step} action {action}"
                );
            }
        }
    }

    #[test]
    fn goto_path_is_a_path_on_the_target_origin_and_the_url_elsewhere() {
        let base = "http://127.0.0.1:4610";
        assert_eq!(goto_path("http://127.0.0.1:4610/next?x=1#h", base), "/next?x=1#h");
        assert_eq!(goto_path("http://127.0.0.1:4610", base), "/");
        assert_eq!(goto_path("HTTP://127.0.0.1:4610/a", base), "/a");
        assert_eq!(goto_path("https://other.example/a", base), "https://other.example/a");
    }

    #[test]
    fn absolute_urls_have_a_scheme() {
        assert!(is_absolute("https://x.test/a"));
        assert!(is_absolute("mailto:a@b"));
        assert!(!is_absolute("/next"));
        assert!(is_absolute("next:page"));
        assert!(!is_absolute("a b:c"));
    }

    #[test]
    fn first_line_drops_the_rest_of_a_multiline_error() {
        assert_eq!(first_line("net::ERR_X\n  at frame"), "net::ERR_X");
        assert_eq!(first_line(""), "");
    }
}
