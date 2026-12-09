//! Teach: turns what the author does by hand on the Live Page into Actions (GLOSSARY: Teach).
//!
//! Port of `packages/core/src/live/teach.ts`. Clicks become `click` (a double-click marks it `double`), typing in a
//! field becomes one `fill` with its final value, a native `<select>` choice becomes `select`, Enter/Escape/Tab and
//! modifier shortcuts become `press`, address-bar navigation becomes `goto`, wheel turns become a page `scroll`, and
//! pressing on an element and letting go over another becomes `drag`. When the page was still busy well after the
//! previous taught Action, the next element Action waits until it is visible first.
//!
//! The rules are pure: the page is read through a closure (`read` below), so they are tested without a browser.

use std::sync::{Arc, Mutex, MutexGuard};

use d2d_api::live::LiveTarget;
use d2d_types::plan::{Action, ClickModifier, WaitCondition};
use d2d_types::util::now_millis;

/// Network activity longer than this after a taught Action means the next element may appear late.
const SLOW_MS: i64 = 1500;
/// Activity this long after an Action is no longer attributed to it (polling, analytics).
const ATTRIBUTE_MS: i64 = 10_000;
/// Keys taught on their own; any other key is taught only as a shortcut (with Ctrl, Alt or Meta held).
const PRESSED_KEYS: [&str; 3] = ["Enter", "Escape", "Tab"];

/// Milliseconds since an epoch. Production uses `now_millis`; tests inject a fake clock.
pub type Clock = fn() -> u64;

#[derive(Default)]
struct Net {
    inflight: u32,
    /// When the requests last all finished (clock ms); 0 before any finished.
    settled_at: u64,
}

/// In-flight requests of a page and when they last all finished. The page feeds it from its network events, on the
/// CDP reader thread, so it is shared behind a lock.
#[derive(Clone)]
pub struct NetworkWatch {
    state: Arc<Mutex<Net>>,
    clock: Clock,
}

impl NetworkWatch {
    pub fn new(clock: Clock) -> Self {
        NetworkWatch { state: Arc::new(Mutex::new(Net::default())), clock }
    }

    /// Wall-clock watch, as the Live Page uses.
    pub fn wall() -> Self {
        Self::new(now_millis)
    }

    fn locked(&self) -> MutexGuard<'_, Net> {
        // A poisoned lock only means another thread panicked while counting; the counter is still usable.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn request_started(&self) {
        self.locked().inflight += 1;
    }

    /// Called for both a finished and a failed request.
    pub fn request_ended(&self) {
        let now = (self.clock)();
        let mut s = self.locked();
        s.inflight = s.inflight.saturating_sub(1);
        if s.inflight == 0 {
            s.settled_at = now;
        }
    }

    /// Whether requests kept running for longer than `SLOW_MS` after `since`.
    pub fn slow_since(&self, since: u64) -> bool {
        let (inflight, settled_at) = {
            let s = self.locked();
            (s.inflight, s.settled_at)
        };
        let busy_until = if inflight > 0 { (self.clock)() } else { settled_at };
        is_slow(since, busy_until)
    }
}

/// `min(busyUntil, since + ATTRIBUTE_MS) - since > SLOW_MS`, in signed arithmetic as the TypeScript is.
fn is_slow(since: u64, busy_until: u64) -> bool {
    let (since, busy_until) = (since as i64, busy_until as i64);
    busy_until.min(since + ATTRIBUTE_MS) - since > SLOW_MS
}

/// A field the author clicked into: its final value is taught as one `fill` when they leave it.
struct Pending {
    target: LiveTarget,
    /// The value when the author arrived, so an untouched field teaches nothing.
    initial: String,
}

pub struct Teacher {
    /// Teach is on: the author's clicks, typing and keys are recorded.
    pub on: bool,
    /// Modifier keys the author holds right now, in the order they went down.
    pub held: Vec<ClickModifier>,
    pending: Option<Pending>,
    /// Clock ms of the last taught Action; 0 when none.
    last_at: u64,
    out: Vec<Action>,
    net: NetworkWatch,
}

/// The `held` name used in key combos (`Control+a`).
fn modifier_name(m: ClickModifier) -> &'static str {
    match m {
        ClickModifier::Alt => "Alt",
        ClickModifier::Control => "Control",
        ClickModifier::ControlOrMeta => "ControlOrMeta",
        ClickModifier::Meta => "Meta",
        ClickModifier::Shift => "Shift",
    }
}

/// The modifier a key press holds down, for keys that are modifiers.
fn modifier_of(key: &str) -> Option<ClickModifier> {
    match key {
        "Shift" => Some(ClickModifier::Shift),
        "Control" => Some(ClickModifier::Control),
        "Alt" => Some(ClickModifier::Alt),
        "Meta" => Some(ClickModifier::Meta),
        _ => None,
    }
}

impl Teacher {
    pub fn new(net: NetworkWatch) -> Self {
        Teacher { on: false, held: Vec::new(), pending: None, last_at: 0, out: Vec::new(), net }
    }

    /// Taught Actions since the last call.
    pub fn take(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.out)
    }

    pub fn reset(&mut self) {
        self.pending = None;
        self.last_at = 0;
        self.out.clear();
    }

    /// The field being typed into, whose fill is taught when the author leaves it.
    pub fn pending_target(&self) -> Option<&LiveTarget> {
        self.pending.as_ref().map(|p| &p.target)
    }

    fn emit(&mut self, a: Action) {
        // A press is one keystroke: waiting before it would split it from the field it belongs to.
        if !matches!(a, Action::Press { .. })
            && self.last_at != 0
            && let Some(selector) = a.selector().filter(|s| !s.is_empty())
            && self.net.slow_since(self.last_at)
        {
            let selector = selector.to_string();
            self.out.push(Action::WaitUntil {
                until: WaitCondition::Visible,
                value: Some(selector),
                timeout: None,
                cut: None,
            });
        }
        self.out.push(a);
        self.last_at = (self.net.clock)();
    }

    /// A field the author clicked into. `read` returns a field's current value, or `None` when it cannot be read.
    /// Leaving the field first teaches its pending fill.
    pub fn focus(&mut self, target: &LiveTarget, read: &dyn Fn(&str) -> Option<String>) {
        if self.pending.as_ref().is_some_and(|p| p.target.selector == target.selector) {
            return;
        }
        self.flush(read);
        let initial = read(&target.selector).unwrap_or_default();
        self.pending = Some(Pending { target: target.clone(), initial });
    }

    /// Teaches the pending field's `fill` when its value changed. Call before anything that may remove the field.
    pub fn flush(&mut self, read: &dyn Fn(&str) -> Option<String>) {
        let Some(p) = self.pending.take() else { return };
        match read(&p.target.selector) {
            Some(value) if value != p.initial => self.emit(Action::Fill {
                selector: p.target.selector.clone(),
                value,
                fingerprint: Some(p.target.fingerprint.clone()),
                at: None,
                wait_for: None,
            }),
            _ => {}
        }
    }

    fn modifiers_now(&self) -> Option<Vec<ClickModifier>> {
        (!self.held.is_empty()).then(|| self.held.clone())
    }

    pub fn click(&mut self, target: &LiveTarget) {
        let modifiers = self.modifiers_now();
        self.emit(Action::Click {
            selector: target.selector.clone(),
            fingerprint: Some(target.fingerprint.clone()),
            at: None,
            wait_for: None,
            modifiers,
            double: None,
        });
    }

    /// The second press of a double-click on the element whose click was just taught: merges into that click.
    pub fn double_click(&mut self, target: &LiveTarget) {
        // Not through `emit`: a wait between the two presses would keep them from merging, and they are one gesture.
        let modifiers = self.modifiers_now();
        self.out.push(Action::Click {
            selector: target.selector.clone(),
            fingerprint: Some(target.fingerprint.clone()),
            at: None,
            wait_for: None,
            modifiers,
            double: Some(true),
        });
        self.last_at = (self.net.clock)();
    }

    /// Vertical wheel turns of the page, in CSS px (negative: up). Horizontal scrolling is not taught.
    pub fn scroll(&mut self, dy: f64) {
        // JavaScript's Math.round: halves go towards +Infinity (Rust's `round` sends -2.5 to -3).
        let by = (dy + 0.5).floor();
        if by != 0.0 {
            self.emit(Action::Scroll { by: Some(by), selector: None, fingerprint: None, at: None, wait_for: None });
        }
    }

    pub fn drag(&mut self, from: &LiveTarget, to: &LiveTarget) {
        self.emit(Action::Drag {
            selector: from.selector.clone(),
            to: to.selector.clone(),
            to_fingerprint: Some(to.fingerprint.clone()),
            to_at: None,
            fingerprint: Some(from.fingerprint.clone()),
            at: None,
            wait_for: None,
        });
    }

    pub fn select(&mut self, target: &LiveTarget, value: &str) {
        self.emit(Action::Select {
            selector: target.selector.clone(),
            value: value.to_string(),
            fingerprint: Some(target.fingerprint.clone()),
            at: None,
            wait_for: None,
        });
    }

    /// A field's final value, when the page itself reports it (a browser window the author drives).
    pub fn fill(&mut self, target: &LiveTarget, value: &str) {
        self.emit(Action::Fill {
            selector: target.selector.clone(),
            value: value.to_string(),
            fingerprint: Some(target.fingerprint.clone()),
            at: None,
            wait_for: None,
        });
    }

    pub fn goto(&mut self, path: &str) {
        self.emit(Action::Goto { path: path.to_string() });
    }

    /// Tracks modifiers. Returns the key combo to teach for this key-down, if it is one Teach records.
    pub fn key_down(&mut self, key: &str) -> Option<String> {
        if let Some(m) = modifier_of(key) {
            if !self.held.contains(&m) {
                self.held.push(m);
            }
            return None;
        }
        // Shift alone changes the typed character, so it is not a shortcut.
        let chord = self.held.iter().any(|m| *m != ClickModifier::Shift);
        if !PRESSED_KEYS.contains(&key) && !chord {
            return None;
        }
        let mut parts: Vec<&str> = self.held.iter().map(|m| modifier_name(*m)).collect();
        parts.push(key);
        Some(parts.join("+"))
    }

    pub fn key_up(&mut self, key: &str) {
        if let Some(m) = modifier_of(key) {
            self.held.retain(|h| *h != m);
        }
    }

    /// Teaches a key press, inside the field it was pressed in when there was one.
    pub fn press(&mut self, combo: &str, selector: Option<&str>, target: Option<&LiveTarget>) {
        let action = match selector {
            Some(selector) => Action::Press {
                key: combo.to_string(),
                selector: Some(selector.to_string()),
                fingerprint: target.map(|t| t.fingerprint.clone()),
                at: None,
                wait_for: None,
            },
            None => Action::Press { key: combo.to_string(), selector: None, fingerprint: None, at: None, wait_for: None },
        };
        self.emit(action);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use d2d_api::live::{LiveTarget, TargetKind};
    use d2d_types::plan::{Fingerprint, Rect};

    use super::*;

    fn target(selector: &str) -> LiveTarget {
        LiveTarget {
            rect: Rect { x: 0.0, y: 0.0, width: 10.0, height: 10.0 },
            selector: selector.to_string(),
            alternatives: Vec::new(),
            fingerprint: Fingerprint {
                role: None,
                name: None,
                text: None,
                test_id: None,
                tag: "button".into(),
                rect: Rect { x: 0.0, y: 0.0, width: 10.0, height: 10.0 },
            },
            label: "button".into(),
            kind: TargetKind::Other,
            options: None,
        }
    }

    fn no_read(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn slow_only_past_the_threshold_and_capped_at_attribution_window() {
        assert!(!is_slow(0, 1500), "exactly SLOW_MS is not slow");
        assert!(is_slow(0, 1501));
        assert!(!is_slow(1000, 500), "busy before the Action finished is not slow");
        // Busy long after the Action does not count past the attribution window: the cap is `since + ATTRIBUTE_MS`.
        assert!(is_slow(0, 60_000));
    }

    #[test]
    fn key_combos_follow_modifiers_and_shift_alone_is_not_a_shortcut() {
        let mut t = Teacher::new(NetworkWatch::new(|| 0));
        assert_eq!(t.key_down("a"), None);
        assert_eq!(t.key_down("Shift"), None);
        assert_eq!(t.key_down("a"), None, "Shift alone types a capital");
        assert_eq!(t.key_down("Enter"), Some("Shift+Enter".into()));
        t.key_up("Shift");
        assert_eq!(t.key_down("Tab"), Some("Tab".into()));
        assert_eq!(t.key_down("Control"), None);
        assert_eq!(t.key_down("a"), Some("Control+a".into()));
        t.key_up("Control");
        assert_eq!(t.key_down("a"), None);
    }

    #[test]
    fn wheel_turns_round_like_javascript() {
        let mut t = Teacher::new(NetworkWatch::new(|| 0));
        t.scroll(-2.5);
        t.scroll(0.4);
        t.scroll(120.4);
        assert_eq!(
            t.take(),
            vec![
                Action::Scroll { by: Some(-2.0), selector: None, fingerprint: None, at: None, wait_for: None },
                Action::Scroll { by: Some(120.0), selector: None, fingerprint: None, at: None, wait_for: None },
            ]
        );
    }

    #[test]
    fn fill_is_taught_only_when_the_value_changed() {
        let mut t = Teacher::new(NetworkWatch::new(|| 0));
        let field = target("#q");
        let value = std::cell::RefCell::new(String::from("old"));
        let read = |_: &str| Some(value.borrow().clone());
        t.focus(&field, &read);
        t.flush(&read);
        assert!(t.take().is_empty(), "unchanged field teaches nothing");
        t.focus(&field, &read);
        *value.borrow_mut() = "new".into();
        t.flush(&read);
        let out = t.take();
        assert_eq!(out.len(), 1);
        assert!(matches!(&out[0], Action::Fill { selector, value, .. } if selector == "#q" && value == "new"));
        t.focus(&target("#other"), &no_read);
        assert!(t.pending_target().is_some());
    }

    /// Only this test uses the fake clock, so its global state is not shared with other tests.
    static NOW: AtomicU64 = AtomicU64::new(0);
    fn fake_clock() -> u64 {
        NOW.load(Ordering::SeqCst)
    }

    #[test]
    fn element_action_waits_until_visible_after_slow_network() {
        let net = NetworkWatch::new(fake_clock);
        let mut t = Teacher::new(net.clone());
        t.on = true;
        NOW.store(1000, Ordering::SeqCst);
        t.click(&target("#first"));
        // A request that finishes 2 s after the click: the next element may appear late.
        NOW.store(1500, Ordering::SeqCst);
        net.request_started();
        NOW.store(3000, Ordering::SeqCst);
        net.request_ended();
        t.click(&target("#second"));
        let out = t.take();
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(matches!(&out[1], Action::WaitUntil { until: WaitCondition::Visible, value: Some(v), .. } if v == "#second"));
        // The press that follows a click is never preceded by a wait.
        t.press("Enter", Some("#second"), None);
        t.press("Escape", None, None);
        let out = t.take();
        assert!(out.iter().all(|a| !matches!(a, Action::WaitUntil { .. })), "{out:?}");
    }

    #[test]
    fn double_click_merges_without_wait() {
        let mut t = Teacher::new(NetworkWatch::new(|| 0));
        t.click(&target("#b"));
        t.double_click(&target("#b"));
        let out = t.take();
        assert_eq!(out.len(), 2);
        assert!(matches!(&out[1], Action::Click { double: Some(true), .. }));
    }
}
