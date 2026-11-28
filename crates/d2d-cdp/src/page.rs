//! A tab we drive: a CDP session on one target, with the page-level calls the rest of the engine shares.

use std::cell::{Ref, RefCell};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use d2d_types::{Result, err};
use serde_json::{Value, json};

use crate::auth;
use crate::cdp::{Session as CdpSession, lock};
use crate::frames::{Frames, Net, Realm};
use crate::input::Input;
use crate::js;

/// A navigation that never reaches `load` (a hung server, a page stuck on a script) is reported, not waited on forever.
const NAV_TIMEOUT: Duration = Duration::from_secs(30);

/// One tab. `session` is its flat CDP session; `target_id` is what we close when we are done with it.
pub struct Page {
    pub session: CdpSession,
    pub target_id: String,
    /// The page's frames (its own session plus out-of-process iframes). Synced before each resolve.
    frames: RefCell<Frames>,
    /// Requests in flight, for `networkidle`.
    net: RefCell<Net>,
    /// Pointer position, held buttons and modifiers, so each input event carries the state Chromium expects.
    pub(crate) input: RefCell<Input>,
    /// Origins of every frame this page has loaded, for `storageState`: localStorage is per origin.
    origins: Arc<Mutex<BTreeSet<String>>>,
}

impl Page {
    /// Enables the page domain so `goto` can see load events. Origin, frame and network tracking subscribe before
    /// the domain is enabled, so the first navigation is not missed.
    pub fn new(session: CdpSession, target_id: String) -> Result<Page> {
        let origins = Arc::new(Mutex::new(BTreeSet::new()));
        let seen = Arc::clone(&origins);
        session.on("Page.frameNavigated", move |_, ev| {
            if let Some(o) = auth::frame_origin(ev) {
                lock(&seen).insert(o);
            }
        });
        session.call("Page.enable", json!({}))?;
        let frames = Frames::new(session.clone())?;
        let net = Net::new(&session)?;
        Ok(Page {
            session,
            target_id,
            frames: RefCell::new(frames),
            net: RefCell::new(net),
            input: RefCell::default(),
            origins,
        })
    }

    /// The top document: where every selector starts.
    pub fn top(&self) -> Realm {
        Realm::top(self.session.clone())
    }

    /// Navigates and waits for the `load` event. A navigation error (DNS, refused, TLS) is returned as the
    /// browser's own text, e.g. `net::ERR_NAME_NOT_RESOLVED`.
    pub fn goto(&self, url: &str) -> Result<()> {
        let loaded = self.session.events("Page.loadEventFired");
        let reply = self.session.call_timeout("Page.navigate", json!({"url": url}), NAV_TIMEOUT)?;
        if let Some(e) = reply.get("errorText").and_then(Value::as_str) {
            return Err(err!("{e}"));
        }
        loaded.recv_timeout(NAV_TIMEOUT).map_err(|_| err!("{url} did not finish loading within {}s", NAV_TIMEOUT.as_secs()))?;
        Ok(())
    }

    /// The URL of the top document now (`location.href`).
    pub fn url(&self) -> Result<String> {
        Ok(self.evaluate("location.href")?.as_str().unwrap_or_default().to_string())
    }

    /// Runs `expr` in the top document and returns its value by value (a promise is awaited). A thrown exception
    /// becomes the error.
    pub fn evaluate(&self, expr: &str) -> Result<Value> {
        eval_in(&self.session, None, expr, true)
    }

    /// A PNG of the viewport. The pixels are device pixels: at the default device scale factor (1) they are CSS
    /// pixels, otherwise they are CSS pixels times `Session::dpr`.
    pub fn screenshot_css(&self) -> Result<Vec<u8>> {
        let reply = self.session.call("Page.captureScreenshot", json!({"format": "png"}))?;
        let data = reply.get("data").and_then(Value::as_str).unwrap_or_default();
        d2d_types::util::base64_decode(data).ok_or_else(|| err!("Page.captureScreenshot returned no image"))
    }

    /// Calls `f` with the URL of each top-document navigation (not iframes, not same-document history changes).
    /// The subscription lasts as long as the page.
    pub fn on_navigated(&self, f: impl Fn(&str) + Send + Sync + 'static) {
        self.session.on("Page.frameNavigated", move |_, ev| {
            if ev.params.pointer("/frame/parentId").is_none() {
                if let Some(url) = ev.params.pointer("/frame/url").and_then(Value::as_str) {
                    f(url);
                }
            }
        });
    }

    /// Exposes `window[name](payload)` to the page; each call runs `f` with its string payload. Used by the
    /// Live Page to hear back from injected code.
    pub fn add_binding(&self, name: &str, f: impl Fn(&str) + Send + Sync + 'static) -> Result<()> {
        self.session.call("Runtime.enable", json!({}))?;
        self.session.call("Runtime.addBinding", json!({"name": name}))?;
        let name = name.to_string();
        self.session.on("Runtime.bindingCalled", move |_, ev| {
            if ev.params.get("name").and_then(Value::as_str) == Some(name.as_str()) {
                if let Some(payload) = ev.params.get("payload").and_then(Value::as_str) {
                    f(payload);
                }
            }
        });
        Ok(())
    }

    /// The origins this page has loaded so far, sorted.
    pub(crate) fn origins(&self) -> Vec<String> {
        lock(&self.origins).iter().cloned().collect()
    }

    /// The frame tree as of now: new out-of-process iframes and their contexts are picked up before it is returned.
    pub fn frames(&self) -> Result<Ref<'_, Frames>> {
        self.frames.borrow_mut().sync()?;
        Ok(self.frames.borrow())
    }

    /// True once no request has been in flight for `quiet`.
    pub(crate) fn network_idle(&self, quiet: Duration) -> bool {
        self.net.borrow_mut().idle(quiet)
    }

    /// Installs the on-screen overlay for every document this page loads, and into the current one. The init script
    /// runs in every frame, as Playwright's `addInitScript` does.
    pub fn install_overlay(&self) -> Result<()> {
        self.session.call("Page.addScriptToEvaluateOnNewDocument", json!({"source": js::OVERLAY}))?;
        self.evaluate(js::OVERLAY)?;
        Ok(())
    }
}

/// Runs `expr` in one execution context of `session` (its default one when `context` is None). With `by_value`
/// the value comes back; without it the whole result object comes back, so its `objectId` can be used later.
pub(crate) fn eval_in(session: &CdpSession, context: Option<i64>, expr: &str, by_value: bool) -> Result<Value> {
    let mut params = json!({"expression": expr, "returnByValue": by_value, "awaitPromise": true});
    if let Some(c) = context {
        params["contextId"] = json!(c);
    }
    let reply = session.call("Runtime.evaluate", params)?;
    if let Some(ex) = reply.get("exceptionDetails") {
        let msg = ex
            .pointer("/exception/description")
            .and_then(Value::as_str)
            .or_else(|| ex.get("text").and_then(Value::as_str))
            .unwrap_or("exception");
        return Err(err!("{}", msg.lines().next().unwrap_or(msg)));
    }
    let result = reply.get("result").cloned().unwrap_or(Value::Null);
    if by_value {
        Ok(result.get("value").cloned().unwrap_or(Value::Null))
    } else {
        Ok(result)
    }
}
