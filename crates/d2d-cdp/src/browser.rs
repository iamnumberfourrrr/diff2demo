//! How a browser is obtained. Everything after this (Actions, overlay, capture) is the same engine.
//!
//! Three sources, as in the TS `openSession`:
//! - `launch`: a Chrome we start (headless unless the config says headed), in a fresh browser context.
//! - `attach`: a new tab in the author's running Chrome, in its default, signed-in context. We close only our
//!   own tab; the author's browser and their other tabs are left alone.
//! - `remote`: a browser service reached over CDP; a fresh context, like launch.
//!
//! Where the TS asks Playwright to do a thing, we send the same CDP command ourselves: `newContext` becomes
//! `Target.createBrowserContext`, `page.setViewportSize` becomes `Emulation.setDeviceMetricsOverride`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use d2d_types::config::{BrowserConfig, BrowserSource, DEFAULT_VIEWPORT, Viewport};
use d2d_types::device::DevicePreset;
use d2d_types::error::Ctx;
use d2d_types::{Result, err};
use serde_json::{Value, json};

use crate::auth::State;
use crate::cdp::{self, Conn, Session as CdpSession};
use crate::page::Page;

const OWN_CHROME_HELP: &str = "In your Chrome (144 or later) open chrome://inspect/#remote-debugging and turn remote debugging on, then click Allow when Chrome asks.";

/// Chrome ≥ 136 ignores --remote-debugging-port on the default profile, so a port-based attach needs its own
/// --user-data-dir.
fn attach_help() -> String {
    let chrome = if cfg!(target_os = "macos") {
        "\"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome\""
    } else {
        "google-chrome"
    };
    format!(
        "Use endpoint \"auto\" for your everyday Chrome ({OWN_CHROME_HELP}), or start a separate debugging Chrome \
         and use http://127.0.0.1:9222:\n  {chrome} --remote-debugging-port=9222 --user-data-dir=\"$HOME/.config/diff2demo/chrome\""
    )
}

/// Your own Chrome asks you to click Allow before it accepts the connection: leave time for that.
const OWN_CONNECT_TIMEOUT: Duration = Duration::from_secs(90);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a freshly started Chrome may take to write its DevToolsActivePort file.
const LAUNCH_PORT_WAIT: Duration = Duration::from_secs(20);
/// Teardown must never hang the caller: a dead browser just gets killed.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// What the author asked for, shared by all sources.
pub struct SessionOptions {
    pub viewport: Viewport,
    /// launch/remote only: the Auth Profile's state (see `auth::load_profile`). Attach uses the browser's own.
    pub auth: Option<State>,
    /// launch/remote only; default 2 (the retina rendering the author's Mac shows).
    pub device_scale_factor: Option<f64>,
    /// launch only: the Chrome to start; default is [`crate::find_chrome`].
    pub chrome: Option<PathBuf>,
    /// launch/remote only: show the page as this phone (mobile web, ADR 0013). Its viewport, pixel ratio and
    /// user agent replace `viewport` and `device_scale_factor`, and the page's input becomes touch.
    pub device: Option<DevicePreset>,
}

impl Default for SessionOptions {
    fn default() -> Self {
        SessionOptions { viewport: DEFAULT_VIEWPORT, auth: None, device_scale_factor: None, chrome: None, device: None }
    }
}

/// A page we drive, plus what it takes to tear it down. Dropping a `Session` closes our own tab (attach) or
/// our browser context (launch, remote), disconnects, and kills a browser we started.
pub struct Session {
    pub page: Page,
    /// The emulated size in CSS px. For an attached tab, the largest size that fits its surface.
    pub viewport: Viewport,
    /// Device pixels per CSS pixel of captured frames.
    pub dpr: f64,
    pub conn: Conn,
    /// Our browser context (`None` for attach, which uses the author's default context).
    context_id: Option<String>,
    /// Our tab in the author's browser, closed on drop.
    target_id: Option<String>,
    /// The Chrome we started and its throwaway profile.
    _proc: ProcGuard,
}

impl Session {
    /// The browser context this page lives in (`None` = the author's default). Auth state is read from it.
    pub(crate) fn context_id(&self) -> Option<&str> {
        self.context_id.as_deref()
    }

    /// The cookies of this session's context and the localStorage of every origin the page has loaded: what
    /// Playwright's `storageState` holds, so a later session can start logged in.
    pub fn storage_state(&self) -> Result<State> {
        let browser = self.conn.browser();
        crate::auth::capture(&browser, &self.page, self.context_id(), &self.page.origins())
    }

    /// Writes `storage_state()` to `path` as storageState JSON.
    pub fn save_state(&self, path: &Path) -> Result<()> {
        crate::auth::save_state(path, &self.storage_state()?)
    }

    /// Ends the session now. Same as dropping it; spelled out where the caller wants the teardown visible.
    pub fn close(self) {}
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.conn.is_closed() {
            return;
        }
        let browser = self.conn.browser();
        if let Some(t) = self.target_id.take() {
            close_target(&browser, &t);
        }
        if let Some(c) = self.context_id.take() {
            close_context(&browser, &c);
        }
        self.conn.close();
    }
}

/// A Chrome process we started, and its profile directory. Killing on drop means an error midway through
/// startup never leaves a browser running.
#[derive(Default)]
struct ProcGuard {
    child: Option<Child>,
    profile: Option<PathBuf>,
}

impl Drop for ProcGuard {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(p) = self.profile.take() {
            let _ = fs::remove_dir_all(p);
        }
    }
}

/// The device emulation applied to launched and remote pages (not to an attached tab, which keeps its own).
/// Locale and timezone are the host's, as the TS build sets them from `Intl`, so a page sees the author's own.
struct Emulation {
    viewport: Viewport,
    dpr: f64,
    /// A phone: mobile layout (meta viewport honoured), touch input and this user agent.
    mobile_ua: Option<&'static str>,
}

/// Opens the page for `cfg` with `opts`. The caller keeps the [`Session`] alive for as long as it drives the page.
pub fn open_session(cfg: &BrowserConfig, opts: SessionOptions) -> Result<Session> {
    if matches!(cfg.source, BrowserSource::Attach) {
        let ep = non_empty(cfg.endpoint.as_deref()).unwrap_or("auto");
        return attach(ep, opts.viewport);
    }
    let emu = match opts.device {
        Some(d) => Emulation { viewport: d.viewport, dpr: d.device_scale_factor, mobile_ua: Some(d.user_agent) },
        None => Emulation { viewport: opts.viewport, dpr: opts.device_scale_factor.unwrap_or(2.0), mobile_ua: None },
    };
    match cfg.source {
        BrowserSource::Remote => remote(cfg, emu, opts.auth.as_ref()),
        _ => {
            let (conn, proc) = start_chrome(cfg.headed.unwrap_or(false), opts.chrome.as_deref())?;
            fresh_page(conn, proc, opts.auth.as_ref(), Some(emu))
        }
    }
}

/// A page the author drives by hand while diff2demo watches (Teach in a browser window, `diff2demo teach`).
/// Nothing is emulated, so the app looks as it does to the author.
/// - `attach`: a new tab in the author's own Chrome, brought to the front, with that browser's sign-in.
/// - anything else: a Chrome window we start (visible unless `headed` is `false`), signed in from `auth`.
pub fn open_hand_session(cfg: &BrowserConfig, auth: Option<&State>) -> Result<Session> {
    if matches!(cfg.source, BrowserSource::Attach) {
        let ep = non_empty(cfg.endpoint.as_deref()).unwrap_or("auto");
        let (conn, target) = attach_tab(ep)?;
        let browser = conn.browser();
        let page = match Page::new(conn.attach(&target)?, target.clone()) {
            Ok(p) => p,
            Err(e) => {
                close_target(&browser, &target);
                return Err(e);
            }
        };
        let _ = page.session.call("Page.bringToFront", json!({}));
        let dpr = page.evaluate("devicePixelRatio").ok().and_then(|v| v.as_f64()).filter(|d| *d > 0.0).unwrap_or(1.0);
        let viewport = window_size(&page).unwrap_or(DEFAULT_VIEWPORT);
        return Ok(Session { page, viewport, dpr, conn, context_id: None, target_id: Some(target), _proc: ProcGuard::default() });
    }
    let (conn, proc) = start_chrome(cfg.headed.unwrap_or(true), None)?;
    let mut s = fresh_page(conn, proc, auth, None)?;
    if let Some(v) = window_size(&s.page) {
        s.viewport = v;
    }
    Ok(s)
}

/// The page's own size in CSS px, when it reports one.
fn window_size(page: &Page) -> Option<Viewport> {
    let v = page.evaluate("[innerWidth, innerHeight]").ok()?;
    let n = |i: usize| v.get(i).and_then(Value::as_f64).filter(|x| *x >= 1.0).map(|x| x as u32);
    Some(Viewport { width: n(0)?, height: n(1)? })
}

/// A visible Chrome on a blank page with no emulation, for the author to sign in. `auth::open_login` drives it.
pub(crate) fn open_login_session() -> Result<Session> {
    let (conn, proc) = start_chrome(true, None)?;
    fresh_page(conn, proc, None, None)
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.is_empty())
}

fn remote(cfg: &BrowserConfig, emu: Emulation, auth: Option<&State>) -> Result<Session> {
    let ep = non_empty(cfg.endpoint.as_deref()).ok_or_else(|| {
        err!("Browser source \"remote\" needs an endpoint (--endpoint, or browser.endpoint in the config)")
    })?;
    // A Playwright server's websocket speaks Playwright's own protocol, not CDP: nothing here can drive it.
    if ep.starts_with("ws://") && !ep.contains("/devtools/") {
        return Err(err!(
            "{ep} is a Playwright websocket, which diff2demo can't drive: use a Chrome DevTools endpoint (http://host:port) instead"
        ));
    }
    let ws = debugger_ws(ep).map_err(|e| err!("Couldn't connect to {ep} ({}).", first_line(&e.0)))?;
    let conn = Conn::connect_ws(&ws, CONNECT_TIMEOUT)
        .map_err(|e| err!("Couldn't connect to {ep} ({}).", first_line(&e.0)))?;
    fresh_page(conn, ProcGuard::default(), auth, Some(emu))
}

/// Starts Chrome on a fresh profile and connects to its DevTools socket. The port is `0`, so Chrome picks a free one
/// and reports it in `DevToolsActivePort`; that avoids clashes with a port the author already uses.
fn start_chrome(headed: bool, chrome: Option<&Path>) -> Result<(Conn, ProcGuard)> {
    let chrome = match chrome {
        Some(p) => p.to_path_buf(),
        None => crate::find_chrome()?,
    };
    let profile = fresh_profile_dir()?;
    let mut args = vec![
        "--remote-debugging-port=0".to_string(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        // Without this flag the page sees navigator.webdriver = true, which bot checks on live sites refuse.
        "--disable-blink-features=AutomationControlled".into(),
    ];
    if !headed {
        args.push("--headless=new".into());
    }
    // Chrome's stderr goes to a file in the profile, so a launch that fails can say why.
    let stderr_path = profile.join("chrome-stderr.log");
    let stderr = fs::File::create(&stderr_path).map_or_else(|_| Stdio::null(), Stdio::from);
    let child = Command::new(&chrome)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr)
        .spawn()
        .map_err(|e| err!("starting {}: {e}", chrome.display()))?;
    // Owned from here on, so every early return below kills the process and removes the profile.
    let mut proc = ProcGuard { child: Some(child), profile: Some(profile.clone()) };
    // Stops waiting as soon as Chrome exits: a Chrome that cannot start says so at once.
    let has_exited = |p: &mut ProcGuard| p.child.as_mut().and_then(|c| c.try_wait().ok().flatten());
    let found = cdp::wait_until(LAUNCH_PORT_WAIT, || match active_port_ws(&profile) {
        Some(ws) => Some(Some(ws)),
        None => has_exited(&mut proc).map(|_| None),
    });
    let Some(Some(ws)) = found else {
        let exited = has_exited(&mut proc);
        let state = exited.map_or_else(|| "is still running".to_string(), |s| format!("exited ({s})"));
        return Err(err!(
            "{} started but never opened its debugging port; it {state}.{}",
            chrome.display(),
            stderr_tail(&stderr_path)
        ));
    };
    let conn = Conn::connect_ws(&ws, CONNECT_TIMEOUT)?;
    Ok((conn, proc))
}

/// The last lines Chrome wrote to stderr, as a suffix for an error message (empty when there are none).
fn stderr_tail(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    // A crashing Chrome ends with a stack trace; the frames say nothing to a user, the lines before them do.
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#') && t != "[end of stack trace]"
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("\nChrome's last output:\n  {}", lines[lines.len().saturating_sub(12)..].join("\n  "))
}

fn fresh_profile_dir() -> Result<PathBuf> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("d2d-chrome-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).ctx(format!("creating a browser profile at {}", dir.display()))?;
    Ok(dir)
}

/// Creates a browser context (for the auth state and isolation), one tab in it, and emulates it as asked.
/// Anything that fails after the context exists disposes it again.
fn fresh_page(conn: Conn, proc: ProcGuard, auth: Option<&State>, emu: Option<Emulation>) -> Result<Session> {
    let browser = conn.browser();
    let ctx = str_field(&browser.call("Target.createBrowserContext", json!({}))?, "browserContextId")?;
    let viewport = emu.as_ref().map_or(DEFAULT_VIEWPORT, |e| e.viewport.clone());
    let dpr = emu.as_ref().map_or(1.0, |e| e.dpr);
    match open_page_in(&conn, &ctx, auth, emu.as_ref()) {
        Ok(page) => Ok(Session {
            page,
            viewport,
            dpr,
            conn,
            context_id: Some(ctx),
            target_id: None,
            _proc: proc,
        }),
        Err(e) => {
            close_context(&browser, &ctx);
            Err(e)
        }
    }
}

fn open_page_in(conn: &Conn, ctx: &str, auth: Option<&State>, emu: Option<&Emulation>) -> Result<Page> {
    let browser = conn.browser();
    if let Some(st) = auth {
        crate::auth::apply_cookies(&browser, Some(ctx), st)?;
    }
    let target = str_field(
        &browser.call("Target.createTarget", json!({"url": "about:blank", "browserContextId": ctx}))?,
        "targetId",
    )?;
    let page = Page::new(conn.attach(&target)?, target)?;
    if let Some(st) = auth {
        crate::auth::apply_origins(&page, st)?;
    }
    if let Some(emu) = emu {
        let ua = match emu.mobile_ua {
            Some(ua) => Some(ua.to_string()),
            None => plain_user_agent(&browser),
        };
        emulate(&page, ua, emu)?;
    }
    Ok(page)
}

fn emulate(page: &Page, ua: Option<String>, emu: &Emulation) -> Result<()> {
    let s = &page.session;
    s.call(
        "Emulation.setDeviceMetricsOverride",
        json!({"width": emu.viewport.width, "height": emu.viewport.height, "deviceScaleFactor": emu.dpr, "mobile": emu.mobile_ua.is_some()}),
    )?;
    if emu.mobile_ua.is_some() {
        s.call("Emulation.setTouchEmulationEnabled", json!({"enabled": true, "maxTouchPoints": 5}))?;
        page.input.borrow_mut().touch = true;
    }
    s.call(
        "Emulation.setEmulatedMedia",
        json!({"features": [{"name": "prefers-color-scheme", "value": system_colour_scheme()}]}),
    )?;
    if let Some(ua) = ua {
        s.call("Emulation.setUserAgentOverride", json!({"userAgent": ua}))?;
    }
    s.call("Emulation.setLocaleOverride", json!({"locale": host_locale()}))?;
    s.call("Emulation.setTimezoneOverride", json!({"timezoneId": host_timezone()}))?;
    Ok(())
}

/// The browser's user agent without "HeadlessChrome", which live sites use to refuse automated visitors.
/// `None` (the browser's own) when the browser does not report one.
fn plain_user_agent(browser: &CdpSession) -> Option<String> {
    let v = browser.call("Browser.getVersion", json!({})).ok()?;
    v.get("userAgent")?.as_str().map(|ua| ua.replace("HeadlessChrome/", "Chrome/"))
}

/// Attaches to the author's running Chrome: `auto` reads its DevToolsActivePort, anything else is a CDP endpoint.
fn attach(endpoint: &str, wanted: Viewport) -> Result<Session> {
    let (conn, target) = attach_tab(endpoint)?;
    let browser = conn.browser();
    let built = (|| -> Result<(Page, Viewport, f64)> {
        let page = Page::new(conn.attach(&target)?, target.clone())?;
        // The tab's real surface bounds the viewport: a larger emulated viewport would be cropped.
        let (surface, dpr) = probe_surface(&page)?;
        let viewport = fit_viewport(wanted, surface);
        // deviceScaleFactor 0 keeps the tab's own, so the attached page is not re-rendered at another density.
        page.session.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width": viewport.width, "height": viewport.height, "deviceScaleFactor": 0, "mobile": false}),
        )?;
        Ok((page, viewport, dpr))
    })();
    match built {
        Ok((page, viewport, dpr)) => Ok(Session {
            page,
            viewport,
            dpr,
            conn,
            context_id: None,
            target_id: Some(target),
            _proc: ProcGuard::default(),
        }),
        Err(e) => {
            close_target(&browser, &target);
            Err(e)
        }
    }
}

/// Connects to the author's Chrome and opens our own tab in it. Returns the connection and the tab's target id.
fn attach_tab(endpoint: &str) -> Result<(Conn, String)> {
    let own = endpoint == "auto";
    let ws = if own { own_chrome_ws()? } else { attach_ws(endpoint)? };
    let timeout = if own { OWN_CONNECT_TIMEOUT } else { CONNECT_TIMEOUT };
    let conn = Conn::connect_ws(&ws, timeout).map_err(|e| {
        let why = first_line(&e.0);
        if own {
            err!("Couldn't connect to your Chrome ({why}). {OWN_CHROME_HELP}")
        } else {
            err!("Couldn't connect to {endpoint} ({why}). {}", attach_help())
        }
    })?;
    let browser = conn.browser();
    let target = browser
        .call("Target.createTarget", json!({"url": "about:blank"}))
        .and_then(|v| str_field(&v, "targetId"))
        .map_err(|e| {
            err!("{ws} accepted the connection but could not open a tab ({}). {}", first_line(&e.0), attach_help())
        })?;
    Ok((conn, target))
}

/// The WebSocket for an attach endpoint, with the error wording the author sees for each failure.
fn attach_ws(endpoint: &str) -> Result<String> {
    debugger_ws(endpoint).map_err(|e| {
        if e.0.contains("browser-relay") {
            err!("{}. {}", e.0, attach_help())
        } else {
            err!("No Chrome DevTools endpoint answers at {endpoint}. {}", attach_help())
        }
    })
}

/// The browser-level WebSocket behind a CDP endpoint. `ws://…` is used as given; `http://host:port` is asked for
/// its `/json/version`, and the answer is dialled on the host we were given (a port forward reports its own host).
fn debugger_ws(ep: &str) -> Result<String> {
    if ep.starts_with("ws://") {
        return Ok(ep.to_string());
    }
    let Some(rest) = ep.strip_prefix("http://") else {
        return Err(err!("{ep}: expected an http://host:port or ws:// CDP endpoint"));
    };
    let hostport = rest.split('/').next().unwrap_or(rest);
    let info = cdp::http_get_json(hostport, "/json/version")?;
    // The omp browser-relay speaks only a raw-CDP subset: Playwright could neither open nor see its tabs,
    // and diff2demo cannot host its tab through it either.
    if info.get("ompRelayVersion").is_some() {
        return Err(err!("{ep} is an omp browser-relay, which can't host diff2demo's tab"));
    }
    let url = str_field(&info, "webSocketDebuggerUrl").map_err(|_| err!("{ep}/json/version names no webSocketDebuggerUrl"))?;
    Ok(cdp::rewrite_authority(&url, hostport))
}

/// The browser WebSocket of the everyday Chrome: its DevToolsActivePort holds the port and path (the path changes per launch).
fn own_chrome_ws() -> Result<String> {
    for dir in chrome_profile_dirs() {
        if let Some(ws) = active_port_ws(&dir) {
            return Ok(ws);
        }
    }
    Err(err!("Your Chrome isn't open for debugging. {OWN_CHROME_HELP}"))
}

/// Profile folders of the everyday Chrome, where Chrome ≥ 144 writes DevToolsActivePort once remote debugging is on.
fn chrome_profile_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    if cfg!(target_os = "macos") {
        ["Google/Chrome", "Google/Chrome Beta", "Google/Chrome Canary", "Chromium"]
            .iter()
            .map(|d| home.join("Library/Application Support").join(d))
            .collect()
    } else {
        ["google-chrome", "google-chrome-beta", "chromium"].iter().map(|d| home.join(".config").join(d)).collect()
    }
}

/// `ws://127.0.0.1:<port><path>` from a profile's DevToolsActivePort, if Chrome has written one.
fn active_port_ws(profile: &Path) -> Option<String> {
    let text = fs::read_to_string(profile.join("DevToolsActivePort")).ok()?;
    let mut lines = text.lines().map(str::trim);
    let port = lines.next().filter(|p| !p.is_empty())?;
    let path = lines.next().filter(|p| !p.is_empty())?;
    Some(format!("ws://127.0.0.1:{port}{path}"))
}

/// Reads the tab's surface size from one throwaway screencast frame, in CSS px, plus its device pixel ratio.
fn probe_surface(page: &Page) -> Result<(Viewport, f64)> {
    let frames = page.session.events("Page.screencastFrame");
    let dpr = page.evaluate("devicePixelRatio").ok().and_then(|v| v.as_f64()).filter(|d| *d > 0.0).unwrap_or(1.0);
    page.session.call("Page.startScreencast", json!({"format": "jpeg", "quality": 10}))?;
    let frame = frames.recv_timeout(Duration::from_secs(3)).ok();
    page.session.fire("Page.stopScreencast", json!({}));
    let frame = frame.ok_or_else(|| err!("The attached tab produced no screencast frame (is its window minimized?)"))?;
    let ack_id = frame.params.get("sessionId").cloned().unwrap_or(Value::Null);
    page.session.fire("Page.screencastFrameAck", json!({"sessionId": ack_id}));
    let md = frame.params.get("metadata").cloned().unwrap_or(Value::Null);
    let dim = |k: &str| md.get(k).and_then(Value::as_f64).unwrap_or(0.0).floor() as u32;
    Ok((Viewport { width: dim("deviceWidth"), height: dim("deviceHeight") }, dpr))
}

/// The wanted viewport shrunk to fit the surface: same aspect ratio, width a multiple of 32, even height.
fn fit_viewport(wanted: Viewport, surface: Viewport) -> Viewport {
    let (ww, wh) = (f64::from(wanted.width), f64::from(wanted.height));
    let k = 1f64.min(f64::from(surface.width) / ww).min(f64::from(surface.height) / wh);
    if k >= 1.0 {
        return wanted;
    }
    let w = (ww * k / 32.0).floor() * 32.0;
    let h = (w * wh / ww).round() as u32;
    Viewport { width: w as u32, height: h - (h % 2) }
}

/// The author's OS theme: macOS (and GNOME where available), else light.
fn system_colour_scheme() -> &'static str {
    let out = if cfg!(target_os = "macos") {
        Command::new("defaults").args(["read", "-g", "AppleInterfaceStyle"]).output().ok().and_then(|o| {
            o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim() == "Dark")
        })
    } else {
        Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output()
            .ok()
            .and_then(|o| o.status.success().then(|| String::from_utf8_lossy(&o.stdout).contains("prefer-dark")))
    };
    if out == Some(true) { "dark" } else { "light" }
}

/// The host's locale as a BCP 47 tag, from the POSIX locale variables (`en_US.UTF-8` → `en-US`).
fn host_locale() -> String {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        let Ok(v) = std::env::var(var) else { continue };
        let base = v.split(['.', '@']).next().unwrap_or("");
        if !base.is_empty() && base != "C" && base != "POSIX" {
            return base.replace('_', "-");
        }
    }
    "en-US".to_string()
}

/// The host's IANA timezone: `TZ` if set, else the `/etc/localtime` link.
fn host_timezone() -> String {
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim_start_matches(':');
        if !tz.is_empty() {
            return tz.to_string();
        }
    }
    fs::read_link("/etc/localtime")
        .ok()
        .and_then(|p| {
            let s = p.to_string_lossy().into_owned();
            s.split_once("zoneinfo/").map(|(_, z)| z.to_string())
        })
        .unwrap_or_else(|| "UTC".to_string())
}

fn close_target(browser: &CdpSession, target: &str) {
    let _ = browser.call_timeout("Target.closeTarget", json!({"targetId": target}), CLOSE_TIMEOUT);
}

fn close_context(browser: &CdpSession, ctx: &str) {
    let _ = browser.call_timeout("Target.disposeBrowserContext", json!({"browserContextId": ctx}), CLOSE_TIMEOUT);
}

fn str_field(v: &Value, key: &str) -> Result<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string).ok_or_else(|| err!("the browser's answer has no {key}"))
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or(s)
}
