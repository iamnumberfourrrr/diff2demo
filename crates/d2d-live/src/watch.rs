//! Teach in a browser window the author drives by hand (GLOSSARY: Teach).
//!
//! The Live Page streams the Target App into the Studio and teaches from the input the Studio forwards. Here the
//! author uses a real browser window at its real size, their own Chrome (`attach`) or one we start, and the page
//! itself reports what they do: `watch.js` runs in every document, describes each element at the moment it is used,
//! and calls a binding. The same [`Teacher`] turns those reports into Actions, so a click that waits on the network
//! is taught with its *wait until visible* here too. Each Action keeps the moment it happened, which is what the
//! Steps are cut from afterwards (`d2d_types::taught`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use d2d_api::live::{LiveTarget, TargetKind};
use d2d_cdp::browser::{Session, open_hand_session};
use d2d_cdp::cdp::{Conn, Scope};
use d2d_cdp::{auth, js};
use d2d_studio::util::join_url;
use d2d_types::config::BrowserConfig;
use d2d_types::plan::{ClickModifier, Fingerprint, Rect};
use d2d_types::taught::{Taught, TaughtAction};
use d2d_types::util::now_millis;
use d2d_types::{Result, err};
use serde_json::{Value, json};

use crate::page::goto_path;
use crate::target::label_of;
use crate::teach::{NetworkWatch, Teacher};

const WATCH_JS: &str = include_str!("watch.js");
const BINDING: &str = "__d2d_teach";
/// How long a popup gets to reach a real URL before it is dropped.
const POPUP_WAIT: Duration = Duration::from_secs(5);

pub struct WatchOptions<'a> {
    pub browser: &'a BrowserConfig,
    /// The Auth Profile a window we start is signed in with. The author's own Chrome (`attach`) uses its own sign-in.
    pub auth_profile: Option<&'a str>,
    pub base_url: &'a str,
    pub start_path: &'a str,
}

struct State {
    teacher: Teacher,
    actions: Vec<TaughtAction>,
    marks: Vec<u64>,
    ignored: u32,
    url: String,
    /// The page asked for the navigation under way (a link, a form, a script): it follows from an Action already
    /// taught. A navigation nobody in the page asked for is the author's own: the address bar, back, a bookmark.
    requested: bool,
    /// The start page has loaded: navigations from now on are the author's.
    armed: bool,
}

struct Shared {
    state: Mutex<State>,
    base_url: String,
    start_path: String,
    started: Instant,
    done: AtomicBool,
    closed: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Stamps what the Teacher just wrote with the moment and the page it happened on.
    /// `ago_ms`: how long before now it happened (typing is reported when the field is left).
    fn collect(&self, s: &mut State, secret: bool, ago_ms: u64) {
        let earliest = s.actions.last().map_or(0, |a| a.at_ms);
        let at_ms = self.now_ms().saturating_sub(ago_ms).max(earliest);
        for action in s.teacher.take() {
            s.actions.push(TaughtAction { action, at_ms, url: s.url.clone(), secret });
        }
    }

    fn bar_state(&self, s: &State) -> String {
        let last = json!({"step": s.marks.len() + 1, "actions": s.actions.len()});
        format!("window.__d2d_teach_last={last};window.__d2d_teach_state&&window.__d2d_teach_state(window.__d2d_teach_last)")
    }
}

/// A browser window being watched. Dropping it closes our tab (and a browser we started).
pub struct Watch {
    session: Mutex<Option<Session>>,
    shared: Arc<Shared>,
}

fn target_of(v: &Value) -> Option<LiveTarget> {
    let selector = v.get("selector")?.as_str()?.to_owned();
    let f = v.get("fingerprint")?;
    let text = |k: &str| f.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    let num = |k: &str| f.pointer(&format!("/rect/{k}")).and_then(Value::as_f64).unwrap_or(0.0);
    let rect = Rect { x: num("x"), y: num("y"), width: num("width"), height: num("height") };
    let fingerprint = Fingerprint { role: text("role"), name: text("name"), text: text("text"), test_id: text("testId"), tag: text("tag")?, rect };
    let label = label_of(fingerprint.role.as_deref(), fingerprint.name.as_deref().or(fingerprint.text.as_deref()), &fingerprint.tag);
    let kind = match v.get("kind").and_then(Value::as_str) {
        Some("text") => TargetKind::Text,
        Some("select") => TargetKind::Select,
        _ => TargetKind::Other,
    };
    let alternatives = v
        .get("alternatives")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    Some(LiveTarget { rect, selector, alternatives, fingerprint, label, kind, options: None })
}

fn modifier(name: &str) -> Option<ClickModifier> {
    Some(match name {
        "Alt" => ClickModifier::Alt,
        "Control" => ClickModifier::Control,
        "Meta" => ClickModifier::Meta,
        "Shift" => ClickModifier::Shift,
        _ => return None,
    })
}

/// Applies one report from the page. Returns false for a report that changes nothing the bar shows.
fn apply(shared: &Shared, payload: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(payload) else { return false };
    let kind = v.get("t").and_then(Value::as_str).unwrap_or_default();
    let target = v.get("target").and_then(target_of);
    let mut s = lock(&shared.state);
    let s = &mut *s;
    let mut secret = false;
    let mut ago_ms = 0;
    match (kind, target) {
        ("mark", _) => {
            // A mark before anything was done, or twice in a row, starts no empty Step.
            let now = shared.now_ms();
            let last = s.marks.last().copied().unwrap_or(0);
            if s.actions.last().is_some_and(|a| a.at_ms >= last) && !s.actions.is_empty() {
                s.marks.push(now);
            }
        }
        ("done", _) => shared.done.store(true, Ordering::SeqCst),
        ("stray", _) => s.ignored += 1,
        ("click", Some(t)) | ("dblclick", Some(t)) => {
            s.teacher.held = v
                .get("mods")
                .and_then(Value::as_array)
                .map(|m| m.iter().filter_map(|x| x.as_str().and_then(modifier)).collect())
                .unwrap_or_default();
            if kind == "dblclick" { s.teacher.double_click(&t) } else { s.teacher.click(&t) }
            s.teacher.held.clear();
        }
        ("fill", Some(t)) => {
            secret = v.get("secret").and_then(Value::as_bool).unwrap_or(false);
            ago_ms = v.get("ago").and_then(Value::as_u64).unwrap_or(0);
            s.teacher.fill(&t, v.get("value").and_then(Value::as_str).unwrap_or_default());
        }
        ("select", Some(t)) => s.teacher.select(&t, v.get("value").and_then(Value::as_str).unwrap_or_default()),
        ("press", t) => {
            let Some(key) = v.get("key").and_then(Value::as_str) else { return false };
            s.teacher.press(key, t.as_ref().map(|t| t.selector.as_str()), t.as_ref());
        }
        ("scroll", _) => s.teacher.scroll(v.get("by").and_then(Value::as_f64).unwrap_or(0.0)),
        ("drag", _) => {
            let (Some(from), Some(to)) = (v.get("from").and_then(target_of), v.get("to").and_then(target_of)) else { return false };
            s.teacher.drag(&from, &to);
        }
        _ => return false,
    }
    shared.collect(s, secret, ago_ms);
    true
}

impl Watch {
    /// Opens the window on the start path and starts watching it.
    pub fn open(o: &WatchOptions<'_>) -> Result<Watch> {
        let attach = matches!(o.browser.source, d2d_types::config::BrowserSource::Attach);
        let state = match o.auth_profile {
            Some(name) if !attach => Some(auth::load_profile(name)?),
            _ => None,
        };
        let session = open_hand_session(o.browser, state.as_ref())?;
        let net = NetworkWatch::new(now_millis);
        let mut teacher = Teacher::new(net.clone());
        teacher.on = true;
        let shared = Arc::new(Shared {
            state: Mutex::new(State { teacher, actions: Vec::new(), marks: Vec::new(), ignored: 0, url: String::new(), requested: false, armed: false }),
            base_url: o.base_url.to_owned(),
            start_path: if o.start_path.is_empty() { "/".to_owned() } else { o.start_path.to_owned() },
            started: Instant::now(),
            done: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        });
        let page = &session.page;
        let cdp = &page.session;

        let top = cdp.call("Page.getFrameTree", json!({}))?.pointer("/frameTree/frame/id").and_then(Value::as_str).unwrap_or_default().to_owned();
        cdp.call("Runtime.enable", json!({}))?;
        cdp.call("Runtime.addBinding", json!({"name": BINDING}))?;
        let sh = shared.clone();
        cdp.on("Runtime.bindingCalled", move |conn, ev| {
            if ev.params["name"].as_str() != Some(BINDING) {
                return;
            }
            if let Some(payload) = ev.params["payload"].as_str()
                && apply(&sh, payload)
            {
                let expr = sh.bar_state(&lock(&sh.state));
                conn.fire(ev.session_id.as_deref(), "Runtime.evaluate", json!({"expression": expr}));
            }
        });

        let (sh, frame) = (shared.clone(), top.clone());
        cdp.on("Page.frameRequestedNavigation", move |_, ev| {
            if ev.params["frameId"].as_str() == Some(frame.as_str()) {
                lock(&sh.state).requested = true;
            }
        });
        let sh = shared.clone();
        cdp.on("Page.frameNavigated", move |_, ev| {
            if ev.params.pointer("/frame/parentId").is_some() {
                return;
            }
            let Some(url) = ev.params.pointer("/frame/url").and_then(Value::as_str) else { return };
            let mut s = lock(&sh.state);
            let s = &mut *s;
            let own = s.armed && !std::mem::take(&mut s.requested);
            let moved = url != s.url;
            s.url = url.to_owned();
            if own && moved && url != "about:blank" {
                s.teacher.goto(&goto_path(url, &sh.base_url));
                sh.collect(s, false, 0);
            }
        });
        let sh = shared.clone();
        cdp.on("Page.navigatedWithinDocument", move |_, ev| {
            if let Some(url) = ev.params["url"].as_str() {
                lock(&sh.state).url = url.to_owned();
            }
        });
        // A new document has a new bar: tell it where the count stands.
        for event in ["Page.domContentEventFired", "Page.loadEventFired"] {
            let sh = shared.clone();
            cdp.on(event, move |conn, ev| {
                let expr = sh.bar_state(&lock(&sh.state));
                conn.fire(ev.session_id.as_deref(), "Runtime.evaluate", json!({"expression": expr}));
            });
        }

        let (started, finished, failed) = (net.clone(), net.clone(), net);
        cdp.on("Network.requestWillBeSent", move |_, _| started.request_started());
        cdp.on("Network.loadingFinished", move |_, _| finished.request_ended());
        cdp.on("Network.loadingFailed", move |_, _| failed.request_ended());
        cdp.call("Network.enable", json!({}))?;

        let tid = page.target_id.clone();
        let (sh, gone) = (shared.clone(), tid.clone());
        session.conn.on(Scope::Browser, Some("Target.targetDestroyed"), move |_, ev| {
            if ev.params["targetId"].as_str() == Some(gone.as_str()) {
                sh.closed.store(true, Ordering::SeqCst);
            }
        });
        // A link that opens a new tab opens here instead, as filming does, so the author stays in the watched tab.
        let (opener, session_id, sh) = (tid, cdp.id.clone(), shared.clone());
        session.conn.on(Scope::Browser, Some("Target.targetCreated"), move |conn, ev| {
            let info = &ev.params["targetInfo"];
            if info["openerId"].as_str() != Some(opener.as_str()) || info["type"].as_str() != Some("page") {
                return;
            }
            let Some(popup) = info["targetId"].as_str() else { return };
            let (conn, popup, session_id, sh) = (conn.clone(), popup.to_owned(), session_id.clone(), sh.clone());
            let _ = std::thread::Builder::new().spawn(move || adopt_popup(&conn, session_id.as_deref(), &popup, &sh));
        });
        session.conn.browser().call("Target.setDiscoverTargets", json!({"discover": true}))?;

        let script = format!("{};\n{WATCH_JS}", js::engine_source());
        cdp.call("Page.addScriptToEvaluateOnNewDocument", json!({"source": script}))?;
        if let Err(e) = page.goto(&join_url(o.base_url, o.start_path)) {
            return Err(err!("Cannot open {}: {}", o.start_path, e.0.lines().next().unwrap_or_default()));
        }
        {
            let mut s = lock(&shared.state);
            s.url = page.url().unwrap_or_default();
            s.armed = true;
            s.requested = false;
        }
        Ok(Watch { session: Mutex::new(Some(session)), shared })
    }

    /// How many Actions were taught so far, and which Step the author is on (1-based).
    pub fn counts(&self) -> (usize, usize) {
        let s = lock(&self.shared.state);
        (s.actions.len(), s.marks.len() + 1)
    }

    /// When watching began: the moment every taught time counts from.
    pub fn started(&self) -> Instant {
        self.shared.started
    }

    /// The author pressed *Done* in the page, or closed the tab.
    pub fn is_done(&self) -> bool {
        self.shared.done.load(Ordering::SeqCst) || self.shared.closed.load(Ordering::SeqCst)
    }

    /// Runs `f` on the watched page. For tests, which play the author with real input events.
    #[doc(hidden)]
    pub fn with_page<T>(&self, f: impl FnOnce(&d2d_cdp::page::Page) -> T) -> Option<T> {
        lock(&self.session).as_ref().map(|s| f(&s.page))
    }

    /// Starts a new Step from here, as *New Step* in the page does.
    pub fn mark(&self) {
        apply(&self.shared, r#"{"t":"mark"}"#);
    }

    /// Stops watching, closes our tab and returns what was taught. A field still being typed into is taught first.
    pub fn finish(&self) -> Taught {
        let session = lock(&self.session).take();
        if let Some(session) = session {
            if !self.shared.closed.load(Ordering::SeqCst) {
                // Leaving the field makes the page report its value; the report arrives on the reader thread.
                let _ = session.page.evaluate("document.activeElement && document.activeElement.blur && document.activeElement.blur()");
                std::thread::sleep(Duration::from_millis(150));
            }
            drop(session);
        }
        let s = lock(&self.shared.state);
        Taught { start_path: self.shared.start_path.clone(), actions: s.actions.clone(), marks: s.marks.clone(), ignored_clicks: s.ignored }
    }
}

fn adopt_popup(conn: &Conn, session_id: Option<&str>, popup: &str, shared: &Shared) {
    let browser = conn.browser();
    let deadline = Instant::now() + POPUP_WAIT;
    let url = loop {
        let url = browser
            .call("Target.getTargetInfo", json!({"targetId": popup}))
            .ok()
            .and_then(|v| v["targetInfo"]["url"].as_str().map(str::to_owned))
            .unwrap_or_default();
        if (!url.is_empty() && url != "about:blank") || Instant::now() >= deadline {
            break url;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let _ = browser.call("Target.closeTarget", json!({"targetId": popup}));
    if !url.is_empty() && url != "about:blank" {
        // The page asked for this window, so the navigation follows from the click already taught.
        lock(&shared.state).requested = true;
        let _ = conn.call(session_id, "Page.navigate", json!({"url": url}));
    }
}
