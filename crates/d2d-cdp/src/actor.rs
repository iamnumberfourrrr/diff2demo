//! The Actor performs one Action at a time on the Target App, paced for filming (gliding cursor, typing delay) or
//! unpaced for replays nobody watches. Port of `packages/core/src/engine/actor.ts`.
//!
//! Playwright's locator calls are replaced by JavaScript element operations (`js::act_expr`) and CDP input events
//! (`input.rs`). Waits poll on the calling thread and check the shared `Cancel` between polls.

use std::sync::Arc;
use std::time::{Duration, Instant};

use d2d_types::config::Viewport;
use d2d_types::plan::{Action, ClickModifier, Point, Rect, WaitCondition};
use d2d_types::util::{Cancel, now_millis};
use d2d_types::{Error, Result};
use serde_json::{Value, json};

use crate::input::MouseButton;
use crate::js::{Geometry, act_expr};
use crate::keys::click_modifier_key;
use crate::locate::{Target, locate, top_rect};
use crate::page::Page;

/// Bottom band covered by the caption, and top band: a target inside either is scrolled clear of it.
const CAPTION_BAND: f64 = 110.0;
const TOP_BAND: f64 = 60.0;
/// How long a target may take to appear before its Step fails.
const FIND_TIMEOUT: Duration = Duration::from_millis(6000);
/// Default `waitUntil` timeout, in seconds.
const WAIT_TIMEOUT_SECS: f64 = 30.0;
/// Interval between polls in waits.
const POLL_MS: u64 = 100;
/// Busy indicators (spinners, skeletons) counted by `quiet`.
const BUSY_EXPR: &str = r#"document.querySelectorAll('[aria-busy="true"],.MuiSkeleton-root,.MuiCircularProgress-root,.spinner,.loading').length"#;

/// A point in top-page CSS px.
type Pos = (f64, f64);

/// What a cut wait pauses: the Screencast filming the current Step. Shared with the Actor through an `Arc`, and
/// called through `&self` so a Screencast can be both the filmer and the cutter.
pub trait Cutter: Send + Sync {
    fn cut(&self);
    fn resume(&self);
}

/// Which field of the Action a failure is about: the target (`selector`), a drag's destination (`to`), or the
/// `waitFor` target after the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorField {
    Selector,
    To,
    WaitFor,
}

/// Why an action failed. `NotFound` is a target that never showed up (the author's plan is wrong or the page
/// changed); `Failed` is the browser refusing an operation; `Cancelled` is the run being stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    NotFound,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionError {
    pub kind: ErrorKind,
    pub message: String,
    pub field: Option<ErrorField>,
    pub selector: Option<String>,
}

impl ActionError {
    fn failed(message: impl Into<String>) -> ActionError {
        ActionError { kind: ErrorKind::Failed, message: message.into(), field: None, selector: None }
    }

    fn cancelled() -> ActionError {
        ActionError { kind: ErrorKind::Cancelled, message: "Cancelled".into(), field: None, selector: None }
    }
}

impl std::fmt::Display for ActionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ActionError {}

impl From<ActionError> for Error {
    fn from(e: ActionError) -> Error {
        Error(e.message)
    }
}

/// Everything an Actor needs from its caller, gathered once.
pub struct ActorOptions {
    pub viewport: Viewport,
    pub base_url: String,
    /// Filming (true) or replaying unfilmed (false). `Actor::paced` can change it later, e.g. to replay unfilmed and
    /// then film on the same page.
    pub paced: bool,
    /// Stops the Actor between polls and inside pauses.
    pub cancel: Cancel,
    /// Called with each resolved target, e.g. to record its fingerprint. An error fails the Action.
    pub on_target: Option<Box<dyn FnMut(&Action, ErrorField, &Target) -> Result<()>>>,
    /// The Screencast to pause during cut waits. None when not filming.
    pub cutter: Option<Arc<dyn Cutter>>,
}

impl ActorOptions {
    /// Unpaced, no cutter, no target hook, and a fresh `Cancel`.
    pub fn new(viewport: Viewport, base_url: impl Into<String>) -> ActorOptions {
        ActorOptions {
            viewport,
            base_url: base_url.into(),
            paced: false,
            cancel: Cancel::new(),
            on_target: None,
            cutter: None,
        }
    }
}

pub struct Actor<'a> {
    page: &'a Page,
    /// Viewport size in CSS px.
    viewport: (f64, f64),
    base_url: String,
    cancel: Cancel,
    on_target: Option<Box<dyn FnMut(&Action, ErrorField, &Target) -> Result<()>>>,
    /// Gliding cursor and typing delay when true.
    pub paced: bool,
    /// Set while filming; cut waits pause it.
    pub cutter: Option<Arc<dyn Cutter>>,
    /// Epoch ms at which the current Step's narration ends (filming).
    pub narration_ends: u64,
    /// The last element pointed at in the current Step, in top-page CSS px.
    pub last_box: Option<Rect>,
    /// Caption text, re-applied after each navigation (the page's overlay is new then).
    caption_text: String,
    /// Where the cursor is. Glides start here.
    mouse: Pos,
}

impl<'a> Actor<'a> {
    /// The cursor starts at the centre of the viewport, as a fresh browser shows it.
    pub fn new(page: &'a Page, o: ActorOptions) -> Actor<'a> {
        let viewport = (f64::from(o.viewport.width), f64::from(o.viewport.height));
        Actor {
            page,
            viewport,
            base_url: o.base_url,
            cancel: o.cancel,
            on_target: o.on_target,
            paced: o.paced,
            cutter: o.cutter,
            narration_ends: 0,
            last_box: None,
            caption_text: String::new(),
            mouse: (viewport.0 / 2.0, viewport.1 / 2.0),
        }
    }

    /// Shows `text` as the caption, and re-shows it after navigations. Page-side errors are ignored: a caption that
    /// does not paint must not fail the Step.
    pub fn caption(&mut self, text: &str) {
        self.caption_text = text.to_owned();
        let _ = self.page.evaluate(&format!("window.__d2d&&window.__d2d.caption({})", json!(text)));
    }

    /// Draws the highlight ring around `rect` (top-page CSS px), or clears it with None.
    pub fn ring(&mut self, rect: Option<Rect>) {
        let arg = match rect {
            Some(r) => json!({"x": r.x, "y": r.y, "width": r.width, "height": r.height}),
            None => Value::Null,
        };
        let _ = self.page.evaluate(&format!("window.__d2d&&window.__d2d.ring({arg})"));
    }

    /// Performs one Action. Returns the first failure; the caller decides how to report it.
    pub fn perform(&mut self, a: &Action) -> std::result::Result<(), ActionError> {
        self.check()?;
        let paced = self.paced;
        match a {
            Action::Goto { path } => {
                let url = self.url(path);
                self.page.goto(&url).map_err(|e| ActionError::failed(format!("goto {path}: {}", first_line(&e))))?;
                self.quiet()?;
                self.move_to(self.mouse)?;
                if !self.caption_text.is_empty() {
                    let text = self.caption_text.clone();
                    self.caption(&text);
                }
                return Ok(());
            }
            Action::Wait { seconds, until, cut } => {
                let secs = *seconds;
                if let Some(s) = secs.filter(|s| *s != 0.0 && !s.is_nan()) {
                    self.cutting(cut.unwrap_or(false), |me| me.rest(ms_of(s)))?;
                }
                // Narration timing is a wall-clock promise: wait out whatever is left of it, paced only.
                if until.as_deref() == Some("narration") && paced {
                    let left = self.narration_ends.saturating_sub(now_millis());
                    self.rest(left)?;
                }
                return Ok(());
            }
            Action::WaitUntil { until, value, timeout, cut } => {
                let value = value.clone().unwrap_or_default();
                let timeout = duration_of(timeout.unwrap_or(WAIT_TIMEOUT_SECS));
                self.cutting(cut.unwrap_or(false), |me| me.wait_until(until, &value, timeout))?;
                return Ok(());
            }
            Action::Scroll { by, selector: None, .. } => {
                let dy = by.unwrap_or(self.viewport.1 * 0.6);
                self.page.wheel(0.0, dy).map_err(page_error)?;
                self.rest(if paced { 700 } else { 300 })?;
                return Ok(());
            }
            Action::Press { key, selector: None, .. } => {
                self.page.press(key).map_err(page_error)?;
                return self.quiet();
            }
            _ => {}
        }

        let selector = a.selector().ok_or_else(|| ActionError::failed(format!("{}: no selector", a.name())))?;
        let (target, bx) = self.resolve(a, ErrorField::Selector, selector)?;
        let point = at(bx, at_of(a));
        if !matches!(a, Action::Drag { .. }) {
            self.ring(Some(bx));
        }
        self.glide(point, 1.0)?;
        if paced {
            self.rest(250)?;
        }
        self.act_on(a, &target, point).map_err(|e| wrap_failure(a, selector, e))?;
        if let Some(wf) = wait_for_of(a) {
            if !self.poll(FIND_TIMEOUT, || matches!(locate(self.page, wf), Ok(Some(_))))? {
                return Err(ActionError {
                    kind: ErrorKind::NotFound,
                    message: format!("waitFor {wf}: never became visible"),
                    field: Some(ErrorField::WaitFor),
                    selector: Some(wf.to_owned()),
                });
            }
        }
        // Passive Actions do not change the page, so there is nothing to wait for afterwards.
        if !is_passive(a) {
            self.quiet()?;
        }
        Ok(())
    }

    /// Runs the Action's operation on its resolved target. Page failures come back as `Failed` for `wrap_failure`
    /// to attach the selector to; a `to` target that never appears keeps its own `NotFound`.
    fn act_on(&mut self, a: &Action, t: &Target, point: Pos) -> std::result::Result<(), ActionError> {
        let paced = self.paced;
        match a {
            Action::Click { modifiers, double, .. } => {
                self.click(point, modifiers.as_deref().unwrap_or(&[]), double.unwrap_or(false))?;
            }
            Action::Fill { value, .. } => {
                self.click(point, &[], false)?;
                // An empty fill clears the field the way a select-all + delete would, without the keystrokes.
                self.run_op(t, "fill", Some(""))?;
                let delay = if paced { Duration::from_millis(55) } else { Duration::ZERO };
                self.page.type_text(value, delay).map_err(page_error)?;
            }
            Action::Select { value, .. } => {
                self.run_op(t, "select", Some(value))?;
            }
            Action::Press { key, .. } => {
                self.run_op(t, "focus", None)?;
                self.page.press(key).map_err(page_error)?;
            }
            Action::Drag { to, to_at, .. } => {
                self.page.mouse_down(MouseButton::Left, 1).map_err(page_error)?;
                self.rest(150)?;
                self.glide((point.0 + 12.0, point.1 + 12.0), 1.0)?;
                let (_, dest) = self.resolve(a, ErrorField::To, to)?;
                self.glide(at(dest, *to_at), 0.5)?;
                if paced {
                    self.rest(600)?;
                }
                self.page.mouse_up(MouseButton::Left, 1).map_err(page_error)?;
            }
            // Hover, highlight and scroll only point at the target; the pointer move already did that.
            _ => {}
        }
        Ok(())
    }

    /// Waits for `selector` to show, scrolls it clear of the caption band and top band, and reports it to
    /// `on_target`. Returns the target and its box in top-page CSS px.
    fn resolve(&mut self, a: &Action, field: ErrorField, selector: &str) -> std::result::Result<(Target, Rect), ActionError> {
        let missing = || ActionError {
            kind: ErrorKind::NotFound,
            message: format!("{}: no visible element for {selector}", a.name()),
            field: Some(field),
            selector: Some(selector.to_owned()),
        };
        let mut found = None;
        self.poll(FIND_TIMEOUT, || {
            found = locate(self.page, selector).ok().flatten();
            found.is_some()
        })?;
        let Some(mut target) = found else {
            return Err(missing());
        };
        // Scrolling into view is best effort, as TS's `scrollIntoViewIfNeeded(...).catch(() => {})`: the box below
        // is the authority on whether the target is usable.
        let Some(g) = self.act_geom(&target, "scroll") else {
            return Err(missing());
        };
        let mut bx = top_rect(&target.realm, &g);
        if bx.y < TOP_BAND || bx.y + bx.height > self.viewport.1 - CAPTION_BAND {
            // Tall targets align to their top so their start stays visible; short ones centre.
            self.act_geom(&target, "band");
            self.rest(if self.paced { 450 } else { 100 })?;
            if let Some(g2) = self.act_geom(&target, "geom") {
                bx = top_rect(&target.realm, &g2);
            }
        }
        target.rect = bx;
        self.last_box = Some(bx);
        if let Some(cb) = self.on_target.as_mut() {
            cb(a, field, &target).map_err(|e| ActionError::failed(first_line(&e)))?;
        }
        Ok((target, bx))
    }

    /// Runs one element operation (`js::act_expr`) on the target and returns the element's geometry, or None when
    /// the operation did not produce any.
    fn act_geom(&self, t: &Target, op: &str) -> Option<Geometry> {
        t.realm.eval(&act_expr(op, t.index, None)).ok().and_then(|v| Geometry::from_json(&v))
    }

    fn run_op(&self, t: &Target, op: &str, arg: Option<&str>) -> std::result::Result<(), ActionError> {
        t.realm.eval(&act_expr(op, t.index, arg)).map(|_| ()).map_err(page_error)
    }

    fn url(&self, p: &str) -> String {
        join_url(&self.base_url, p)
    }

    fn move_to(&mut self, p: Pos) -> std::result::Result<(), ActionError> {
        self.page.mouse_move(p.0, p.1).map_err(page_error)?;
        let _ = self.page.evaluate(&format!("window.__d2d&&window.__d2d.cursor({},{})", p.0, p.1));
        self.mouse = p;
        Ok(())
    }

    /// Eased movement so the cursor travels like a hand. Unpaced runs jump once.
    fn glide(&mut self, to: Pos, speed: f64) -> std::result::Result<(), ActionError> {
        if !self.paced {
            return self.move_to(to);
        }
        let from = self.mouse;
        let dist = (to.0 - from.0).hypot(to.1 - from.1);
        let n = (dist / (16.0 * speed)).round().clamp(10.0, 45.0) as u32;
        for k in 1..=n {
            let t = f64::from(k) / f64::from(n);
            let e = if t < 0.5 { 2.0 * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(2) / 2.0 };
            self.move_to((from.0 + (to.0 - from.0) * e, from.1 + (to.1 - from.1) * e))?;
            self.rest(14)?;
        }
        Ok(())
    }

    /// A click: ripple, modifiers held around the presses, then one or two presses (a double-click sends a second
    /// press with clickCount 2, as a real mouse does, so `dblclick` fires). Modifiers are released even on failure.
    fn click(&mut self, p: Pos, modifiers: &[ClickModifier], double: bool) -> std::result::Result<(), ActionError> {
        let _ = self.page.evaluate(&format!("window.__d2d&&window.__d2d.ripple({},{})", p.0, p.1));
        for m in modifiers {
            self.page.key_down(click_modifier_key(*m)).map_err(page_error)?;
        }
        let result = self.press_buttons(double);
        for m in modifiers.iter().rev() {
            let _ = self.page.key_up(click_modifier_key(*m));
        }
        result
    }

    fn press_buttons(&self, double: bool) -> std::result::Result<(), ActionError> {
        let presses: u32 = if double { 2 } else { 1 };
        for n in 1..=presses {
            self.page.mouse_down(MouseButton::Left, n).map_err(page_error)?;
            self.rest(60)?;
            self.page.mouse_up(MouseButton::Left, n).map_err(page_error)?;
        }
        Ok(())
    }

    /// Runs `wait`, left out of the video when `cut` and filming. The wall time it takes does not count against the
    /// narration, so `narration_ends` moves out by the same amount.
    fn cutting(&mut self, cut: bool, wait: impl FnOnce(&Self) -> std::result::Result<(), ActionError>) -> std::result::Result<(), ActionError> {
        let cutter = if cut && self.paced { self.cutter.clone() } else { None };
        let Some(c) = cutter else {
            return wait(&*self);
        };
        let since = now_millis();
        c.cut();
        let result = wait(&*self);
        c.resume();
        self.narration_ends += now_millis().saturating_sub(since);
        result
    }

    fn wait_until(&self, until: &WaitCondition, value: &str, timeout: Duration) -> std::result::Result<(), ActionError> {
        let page = self.page;
        let (ok, what) = match until {
            WaitCondition::Visible => (self.poll(timeout, || matches!(locate(page, value), Ok(Some(_))))?, "never became visible"),
            WaitCondition::Hidden => (self.poll(timeout, || matches!(locate(page, value), Ok(None)))?, "was still visible"),
            WaitCondition::Text => {
                // Playwright's getByText: the deepest element whose text contains the value.
                let sel = format!("internal:text={}", json!(value));
                (self.poll(timeout, || matches!(locate(page, &sel), Ok(Some(_))))?, "the text never appeared")
            }
            WaitCondition::Url => (self.poll(timeout, || page.url().is_ok_and(|u| u.contains(value)))?, "the URL never matched"),
            WaitCondition::NetworkIdle => (self.poll(timeout, || page.network_idle(Duration::from_millis(500)))?, "requests were still in flight"),
        };
        if ok {
            return Ok(());
        }
        let name = match until {
            WaitCondition::Visible => "visible",
            WaitCondition::Hidden => "hidden",
            WaitCondition::Text => "text",
            WaitCondition::Url => "url",
            WaitCondition::NetworkIdle => "network-idle",
        };
        let arg = if value.is_empty() { String::new() } else { format!(" {value}") };
        // A selector wait that times out names its selector, like a waitFor: the caller can tell which wait gave up.
        let (kind, selector) = match until {
            WaitCondition::Visible => (ErrorKind::NotFound, Some(value.to_owned())),
            WaitCondition::Hidden => (ErrorKind::Failed, Some(value.to_owned())),
            _ => (ErrorKind::Failed, None),
        };
        Err(ActionError {
            kind,
            message: format!("waitUntil {name}{arg}: {what} within {}s", timeout.as_secs_f64()),
            field: selector.as_ref().map(|_| ErrorField::WaitFor),
            selector,
        })
    }

    /// Network idle, then the page's busy indicators stop: no spinner, or the same count for a second.
    fn quiet(&mut self) -> std::result::Result<(), ActionError> {
        let page = self.page;
        let start = Instant::now();
        while !page.network_idle(Duration::from_millis(500)) {
            if start.elapsed() >= Duration::from_secs(3) {
                break;
            }
            self.rest(POLL_MS)?;
        }
        let mut last: i64 = -1;
        let mut steady = 0;
        for i in 0..32 {
            self.rest(250)?;
            let busy = page.evaluate(BUSY_EXPR).ok().and_then(|v| v.as_i64()).unwrap_or(0);
            steady = if busy == last { steady + 1 } else { 0 };
            last = busy;
            if i >= 1 && (busy == 0 || steady >= 4) {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Polls `done` every `POLL_MS` until it returns true (Ok(true)) or `timeout` passes (Ok(false)). Cancel is
    /// checked between polls.
    fn poll(&self, timeout: Duration, mut done: impl FnMut() -> bool) -> std::result::Result<bool, ActionError> {
        let start = Instant::now();
        loop {
            if done() {
                return Ok(true);
            }
            if start.elapsed() >= timeout {
                return Ok(false);
            }
            self.rest(POLL_MS)?;
        }
    }

    /// Sleeps `ms`, in slices short enough that Cancel is seen promptly.
    fn rest(&self, ms: u64) -> std::result::Result<(), ActionError> {
        if ms == 0 {
            return Ok(());
        }
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            self.check()?;
            let now = Instant::now();
            if now >= end {
                return Ok(());
            }
            std::thread::sleep((end - now).min(Duration::from_millis(20)));
        }
    }

    fn check(&self) -> std::result::Result<(), ActionError> {
        self.cancel.check().map_err(|_| ActionError::cancelled())
    }
}

fn is_passive(a: &Action) -> bool {
    matches!(a, Action::Highlight { .. } | Action::Hover { .. } | Action::Scroll { .. } | Action::Wait { .. } | Action::WaitUntil { .. })
}

fn at_of(a: &Action) -> Option<Point> {
    match a {
        Action::Click { at, .. }
        | Action::Hover { at, .. }
        | Action::Highlight { at, .. }
        | Action::Fill { at, .. }
        | Action::Select { at, .. }
        | Action::Press { at, .. }
        | Action::Scroll { at, .. }
        | Action::Drag { at, .. } => *at,
        _ => None,
    }
}

fn wait_for_of(a: &Action) -> Option<&str> {
    match a {
        Action::Click { wait_for, .. }
        | Action::Hover { wait_for, .. }
        | Action::Highlight { wait_for, .. }
        | Action::Fill { wait_for, .. }
        | Action::Select { wait_for, .. }
        | Action::Press { wait_for, .. }
        | Action::Scroll { wait_for, .. }
        | Action::Drag { wait_for, .. } => wait_for.as_deref(),
        _ => None,
    }
}

/// A point inside `b` at fractions `p` of its size (centre when None), in top-page CSS px.
fn at(b: Rect, p: Option<Point>) -> Pos {
    let p = p.unwrap_or([0.5, 0.5]);
    (b.x + b.width * p[0], b.y + b.height * p[1])
}

/// Attaches the selector to a page failure inside an element Action, as TS does for `${action} ${selector}: …`.
/// Failures that already carry a field (a `to` target that never showed) and cancellation pass unchanged.
fn wrap_failure(a: &Action, selector: &str, e: ActionError) -> ActionError {
    if e.kind == ErrorKind::Failed && e.field.is_none() {
        ActionError {
            kind: ErrorKind::Failed,
            message: format!("{} {selector}: {}", a.name(), e.message),
            field: Some(ErrorField::Selector),
            selector: Some(selector.to_owned()),
        }
    } else {
        e
    }
}

fn page_error(e: Error) -> ActionError {
    ActionError::failed(first_line(&e))
}

/// The first line of a browser error. Stack traces and multi-line exceptions are not for the author.
fn first_line(e: &Error) -> String {
    e.0.lines().next().unwrap_or(&e.0).to_owned()
}

/// Milliseconds in `secs`, never negative; NaN and negatives are zero, and the cast saturates.
fn ms_of(secs: f64) -> u64 {
    (secs * 1000.0).max(0.0) as u64
}

/// A timeout in seconds as a Duration. Infinity means "never", so it saturates to the longest Duration; NaN means
/// no wait at all.
fn duration_of(secs: f64) -> Duration {
    if secs.is_nan() {
        return Duration::ZERO;
    }
    Duration::try_from_secs_f64(secs.max(0.0)).unwrap_or(Duration::MAX)
}

/// Resolves `p` against `base` like the URL constructor does for the cases the plans use: absolute URLs, absolute
/// paths, and paths relative to the base's directory.
fn join_url(base: &str, p: &str) -> String {
    if p.contains("://") {
        return p.to_owned();
    }
    let Some(scheme_end) = base.find("://").map(|i| i + 3) else {
        return p.to_owned();
    };
    let authority_end = base[scheme_end..].find('/').map_or(base.len(), |i| scheme_end + i);
    let origin = &base[..authority_end];
    if p.starts_with('/') {
        return format!("{origin}{p}");
    }
    let path_base = base.split(['?', '#']).next().unwrap_or(base);
    match path_base[authority_end..].rfind('/') {
        Some(i) => format!("{}{p}", &path_base[..authority_end + i + 1]),
        None => format!("{origin}/{p}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_urls_like_the_url_constructor() {
        assert_eq!(join_url("http://h:8080/app/", "/x?y=1"), "http://h:8080/x?y=1");
        assert_eq!(join_url("http://h:8080/app/index.html", "page"), "http://h:8080/app/page");
        assert_eq!(join_url("http://h:8080", "page"), "http://h:8080/page");
        assert_eq!(join_url("http://h/app?q=1", "x"), "http://h/x");
        assert_eq!(join_url("http://h/app/", "https://other/z"), "https://other/z");
    }

    #[test]
    fn durations_are_never_negative_or_panicking() {
        assert_eq!(ms_of(-3.0), 0);
        assert_eq!(ms_of(f64::NAN), 0);
        assert_eq!(duration_of(f64::NAN), Duration::ZERO);
        assert_eq!(duration_of(-1.0), Duration::ZERO);
        assert_eq!(duration_of(f64::INFINITY), Duration::MAX);
        assert_eq!(duration_of(2.5), Duration::from_millis(2500));
    }

    #[test]
    fn element_point_uses_fractions_of_the_box() {
        let b = Rect { x: 10.0, y: 20.0, width: 100.0, height: 40.0 };
        assert_eq!(at(b, None), (60.0, 40.0));
        assert_eq!(at(b, Some([0.0, 1.0])), (10.0, 60.0));
    }
}
