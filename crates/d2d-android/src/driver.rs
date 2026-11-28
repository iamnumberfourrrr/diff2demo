//! Performs Plan Actions on an Android app: the counterpart of the web `Actor`, with the same errors so the
//! recording loop, Fingerprints and Repair treat both alike.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use d2d_cdp::actor::{ActionError, Cutter, ErrorField, ErrorKind};
use d2d_types::device::AppConfig;
use d2d_types::plan::{Action, Fingerprint, Point, Rect, WaitCondition};
use d2d_types::util::{Cancel, Log, now_millis};
use d2d_types::{Result, err};

use crate::adb::{Shell, input_text_arg, keycode};
use crate::capture::ScreenRecord;
use crate::hierarchy::Hierarchy;
use crate::select;

/// How a driver waits and paces.
pub struct DriverOptions {
    pub app: AppConfig,
    pub cancel: Cancel,
    /// How long a target may take to appear.
    pub timeout: Duration,
    /// Pause between hierarchy dumps while waiting.
    pub poll: Duration,
}

impl DriverOptions {
    pub fn new(app: AppConfig) -> DriverOptions {
        DriverOptions { app, cancel: Cancel::new(), timeout: Duration::from_secs(10), poll: Duration::from_millis(250) }
    }
}

/// Before a paced tap the viewer gets this long to see where it will land.
const PACED_BEFORE_TAP: f64 = 0.45;
/// After a tap the app gets this long to react before the next Action looks at the screen.
const SETTLE: f64 = 0.35;
const HIGHLIGHT_SECS: f64 = 1.4;
const SWIPE_MS: u32 = 450;
const MAX_SCROLLS: usize = 8;

pub struct AndroidDriver {
    shell: Box<dyn Shell>,
    app: AppConfig,
    cancel: Cancel,
    timeout: Duration,
    poll: Duration,
    /// Screen size in device px.
    pub screen: (f64, f64),
    /// Filming (true) or replaying unfilmed (false).
    pub paced: bool,
    /// Epoch ms at which the current Step's Narration ends (filming).
    pub narration_ends: u64,
    /// The last target of the current Step, for the Guide screenshot's ring.
    pub last_box: Option<Rect>,
    /// Set while filming: taps and rings are logged into it, cut waits pause it.
    pub recording: Option<ScreenRecord>,
    found: Option<(ErrorField, Fingerprint)>,
}

fn not_found(field: ErrorField, selector: &str, message: String) -> ActionError {
    ActionError { kind: ErrorKind::NotFound, message, field: Some(field), selector: Some(selector.to_string()) }
}

fn failed(message: impl Into<String>) -> ActionError {
    ActionError { kind: ErrorKind::Failed, message: message.into(), field: None, selector: None }
}

fn cancelled() -> ActionError {
    ActionError { kind: ErrorKind::Cancelled, message: "Cancelled".into(), field: None, selector: None }
}

fn fail(e: d2d_types::Error) -> ActionError {
    failed(e.0)
}

/// `Physical size: 1080x2400`, overridden by `Override size:` when the screen is scaled.
pub fn parse_wm_size(out: &str) -> Option<(f64, f64)> {
    let pick = |prefix: &str| {
        out.lines().find_map(|l| l.trim().strip_prefix(prefix)).and_then(|s| {
            let (w, h) = s.trim().split_once('x')?;
            Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
        })
    };
    pick("Override size:").or_else(|| pick("Physical size:"))
}

impl AndroidDriver {
    /// A driver for the device behind `shell`. Reads the screen size once.
    pub fn new(shell: Box<dyn Shell>, o: DriverOptions) -> Result<AndroidDriver> {
        let size = shell.shell("wm size")?;
        let screen = parse_wm_size(&size).ok_or_else(|| err!("Couldn't read the screen size from `wm size`: {}", size.trim()))?;
        Ok(AndroidDriver {
            shell,
            app: o.app,
            cancel: o.cancel,
            timeout: o.timeout,
            poll: o.poll,
            screen,
            paced: false,
            narration_ends: 0,
            last_box: None,
            recording: None,
            found: None,
        })
    }

    pub fn shell(&self) -> &dyn Shell {
        self.shell.as_ref()
    }

    /// Builds (the app's `build` command, from `repo`) and installs `app.path`, when the config names them.
    pub fn install(&self, repo: &Path, log: &Log) -> Result<()> {
        if let Some(build) = self.app.build.as_deref().filter(|b| !b.trim().is_empty()) {
            log(&format!("Building the app: {build}"));
            let out = Command::new("sh").arg("-c").arg(build).current_dir(repo).output().map_err(|e| err!("{build}: {e}"))?;
            if !out.status.success() {
                let tail: String = String::from_utf8_lossy(&out.stderr).lines().rev().take(15).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
                return Err(err!("The app build failed ({build}):\n{tail}"));
            }
        }
        if let Some(path) = self.app.path.as_deref().filter(|p| !p.trim().is_empty()) {
            let apk = repo.join(path);
            if !apk.exists() {
                return Err(err!("app.path {} does not exist (did the build write it?)", apk.display()));
            }
            log(&format!("Installing {}", apk.display()));
            self.shell.adb(&["install", "-r", "-t", &apk.to_string_lossy()])?;
        }
        Ok(())
    }

    /// A clean status bar for filming: Android's demo mode (12:00, full battery and signal, no notifications).
    /// Best effort: a device that refuses it is filmed as it is.
    pub fn demo_mode(&self, on: bool) {
        let b = |extra: &str| format!("am broadcast -a com.android.systemui.demo -e command {extra}");
        let cmds: Vec<String> = if on {
            vec![
                "settings put global sysui_demo_allowed 1".into(),
                b("enter"),
                b("clock -e hhmm 1200"),
                b("battery -e level 100 -e plugged false"),
                b("network -e wifi show -e level 4 -e mobile show -e datatype none -e level 4"),
                b("notifications -e visible false"),
            ]
        } else {
            vec![b("exit")]
        };
        for c in cmds {
            let _ = self.shell.shell(&c);
        }
    }

    /// Starts the app from its launch screen (force-stopped first, so every run starts the same way).
    pub fn launch(&mut self) -> Result<()> {
        let id = &self.app.id;
        if id.trim().is_empty() {
            return Err(err!("app.id (the package name, e.g. com.example.app) is required"));
        }
        self.shell.shell(&format!("am force-stop {id}"))?;
        match self.app.activity.as_deref() {
            Some(a) => {
                let comp = if a.starts_with('.') || !a.contains('/') { format!("{id}/{a}") } else { a.to_string() };
                self.shell.shell(&format!("am start -W -n {comp}"))?;
            }
            None => {
                self.shell.shell(&format!("monkey -p {id} -c android.intent.category.LAUNCHER 1"))?;
            }
        }
        self.wait_for_app()
    }

    /// Waits until the app's own views are on screen.
    fn wait_for_app(&mut self) -> Result<()> {
        let end = Instant::now() + self.timeout.max(Duration::from_secs(15));
        loop {
            self.cancel.check()?;
            if let Ok(h) = self.dump()
                && h.nodes.iter().any(|n| n.package == self.app.id)
            {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(err!("{} did not come up on screen", self.app.id));
            }
            self.sleep(self.poll.as_secs_f64())?;
        }
    }

    /// The screen's hierarchy now.
    pub fn dump(&self) -> Result<Hierarchy> {
        let mut last = None;
        for _ in 0..3 {
            match self.shell.adb(&["exec-out", "uiautomator", "dump", "/dev/tty"]) {
                Ok(out) => match Hierarchy::parse(&String::from_utf8_lossy(&out)) {
                    Ok(h) => return Ok(h),
                    Err(e) => last = Some(e),
                },
                Err(e) => last = Some(e),
            }
            // "could not get idle state" while an animation runs: try again shortly.
            std::thread::sleep(Duration::from_millis(200));
        }
        Err(last.unwrap_or_else(|| err!("uiautomator dump failed")))
    }

    /// A PNG of the screen, for the Guide.
    pub fn screenshot(&self) -> Result<Vec<u8>> {
        let png = self.shell.adb(&["exec-out", "screencap", "-p"])?;
        if !png.starts_with(b"\x89PNG") {
            return Err(err!("screencap returned no PNG"));
        }
        Ok(png)
    }

    /// What is on screen, for a Repair: the visible named views, and whether `selector` matches.
    pub fn observe(&self, selector: Option<&str>) -> String {
        let Ok(h) = self.dump() else { return String::new() };
        let mut out = h.outline(self.screen, 80);
        if let Some(sel) = selector {
            let n = select::query(&h, self.screen, sel).map(|v| v.len()).unwrap_or(0);
            out = format!("Selector {sel} matches {n} view(s) on screen.\n{out}");
        }
        out
    }

    /// The Fingerprint captured for the last Action's target, once.
    pub fn take_found(&mut self) -> Option<(ErrorField, Fingerprint)> {
        self.found.take()
    }

    /// A new selector for the target `fp` describes, if the screen shows it under another one.
    pub fn find_by_fingerprint(&self, original: &str, fp: &Fingerprint) -> Result<Option<String>> {
        let h = self.dump()?;
        Ok(select::find_by_fingerprint(&h, self.screen, original, fp))
    }

    fn sleep(&self, secs: f64) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(secs.max(0.0));
        loop {
            self.cancel.check()?;
            let now = Instant::now();
            if now >= end {
                return Ok(());
            }
            std::thread::sleep((end - now).min(Duration::from_millis(20)));
        }
    }

    fn pause(&self, secs: f64) -> std::result::Result<(), ActionError> {
        self.sleep(secs).map_err(|_| cancelled())
    }

    /// Waits for `selector` to show; returns the hierarchy it was found in and the node.
    fn locate(&mut self, selector: &str, field: ErrorField, timeout: Duration) -> std::result::Result<(Hierarchy, usize), ActionError> {
        let end = Instant::now() + timeout;
        loop {
            if self.cancel.is_cancelled() {
                return Err(cancelled());
            }
            let h = self.dump().map_err(fail)?;
            let hits = select::query(&h, self.screen, selector)
                .map_err(|e| ActionError { field: Some(field), selector: Some(selector.into()), ..failed(e.0) })?;
            if let Some(&i) = hits.first() {
                return Ok((h, i));
            }
            if Instant::now() >= end {
                return Err(not_found(field, selector, format!("{selector}: nothing on screen matches within {}s", timeout.as_secs())));
            }
            self.pause(self.poll.as_secs_f64())?;
        }
    }

    /// Finds the target, remembers its Fingerprint and box, and returns where to touch it.
    fn target(&mut self, selector: &str, field: ErrorField, at: Option<Point>) -> std::result::Result<(f64, f64, Rect), ActionError> {
        let (h, i) = self.locate(selector, field, self.timeout)?;
        let n = &h.nodes[i];
        self.found = Some((field, select::fingerprint(n)));
        let b = n.bounds;
        self.last_box = Some(b);
        let [fx, fy] = at.unwrap_or([0.5, 0.5]);
        Ok((b.x + b.width * fx, b.y + b.height * fy, b))
    }

    fn input(&self, args: &str) -> std::result::Result<(), ActionError> {
        self.shell.shell(&format!("input {args}")).map(|_| ()).map_err(fail)
    }

    fn tap(&self, x: f64, y: f64) -> std::result::Result<(), ActionError> {
        if self.paced {
            self.pause(PACED_BEFORE_TAP)?;
        }
        if let Some(r) = &self.recording {
            r.tap(x, y);
        }
        self.input(&format!("tap {x:.0} {y:.0}"))
    }

    fn after(&mut self, wait_for: Option<&str>) -> std::result::Result<(), ActionError> {
        self.pause(SETTLE)?;
        if let Some(w) = wait_for {
            self.locate(w, ErrorField::WaitFor, self.timeout.max(Duration::from_secs(15)))?;
        }
        Ok(())
    }

    /// Performs one Action. Returns the first failure; the caller decides how to report it.
    pub fn perform(&mut self, a: &Action) -> std::result::Result<(), ActionError> {
        if self.cancel.is_cancelled() {
            return Err(cancelled());
        }
        match a {
            Action::Goto { path } => self.goto(path),
            Action::Click { selector, at, wait_for, modifiers, double, .. } => {
                if modifiers.as_ref().is_some_and(|m| !m.is_empty()) {
                    return Err(failed("click modifiers have no meaning on Android"));
                }
                let (x, y, _) = self.target(selector, ErrorField::Selector, *at)?;
                self.tap(x, y)?;
                if double.unwrap_or(false) {
                    std::thread::sleep(Duration::from_millis(80));
                    self.input(&format!("tap {x:.0} {y:.0}"))?;
                }
                self.after(wait_for.as_deref())
            }
            Action::Highlight { selector, at, wait_for, .. } => {
                let (_, _, b) = self.target(selector, ErrorField::Selector, *at)?;
                if let Some(r) = &self.recording {
                    r.ring(b, HIGHLIGHT_SECS);
                }
                if self.paced {
                    self.pause(HIGHLIGHT_SECS)?;
                }
                self.after(wait_for.as_deref())
            }
            Action::Fill { selector, value, at, wait_for, .. } => {
                let (x, y, _) = self.target(selector, ErrorField::Selector, *at)?;
                self.tap(x, y)?;
                self.pause(0.3)?;
                self.clear_focused()?;
                self.type_text(value)?;
                self.after(wait_for.as_deref())
            }
            Action::Press { key, selector, at, wait_for, .. } => {
                if let Some(sel) = selector {
                    let (x, y, _) = self.target(sel, ErrorField::Selector, *at)?;
                    self.tap(x, y)?;
                    self.pause(0.2)?;
                }
                self.press(key)?;
                self.after(wait_for.as_deref())
            }
            Action::Scroll { by, selector, wait_for, .. } => {
                match selector {
                    Some(sel) => self.scroll_to(sel)?,
                    None => self.scroll_by(by.unwrap_or(self.screen.1 * 0.5))?,
                }
                self.after(wait_for.as_deref())
            }
            Action::Drag { selector, to, at, to_at, wait_for, .. } => {
                let (x1, y1, _) = self.target(selector, ErrorField::Selector, *at)?;
                let from_fp = self.found.take();
                let (x2, y2, _) = self.target(to, ErrorField::To, *to_at)?;
                // The source's Fingerprint matters most: keep it, unless the destination is the one just found.
                if let Some(fp) = from_fp {
                    self.found = Some(fp);
                }
                if let Some(r) = &self.recording {
                    r.tap(x1, y1);
                }
                let dnd = format!("draganddrop {x1:.0} {y1:.0} {x2:.0} {y2:.0} 1200");
                if self.input(&dnd).is_err() {
                    self.input(&format!("swipe {x1:.0} {y1:.0} {x2:.0} {y2:.0} 1200"))?;
                }
                self.after(wait_for.as_deref())
            }
            Action::Hover { .. } => Err(failed("hover has no meaning on Android (a touch screen)")),
            Action::Select { .. } => Err(failed("select has no meaning on Android: tap the dropdown, then tap the option")),
            Action::Wait { seconds, until, cut } => {
                let secs = if until.as_deref() == Some("narration") {
                    if !self.paced {
                        return Ok(());
                    }
                    (self.narration_ends.saturating_sub(now_millis())) as f64 / 1000.0
                } else {
                    seconds.unwrap_or(1.0)
                };
                self.cut_while(cut.unwrap_or(false), |d| d.pause(secs))
            }
            Action::WaitUntil { until, value, timeout, cut } => {
                let t = Duration::from_secs_f64(timeout.unwrap_or(30.0).max(0.1));
                let until = *until;
                let value = value.clone().unwrap_or_default();
                self.cut_while(cut.unwrap_or(false), |d| d.wait_until(until, &value, t))
            }
        }
    }

    /// Runs `f`, leaving its time out of the video when `cut`.
    fn cut_while(
        &mut self,
        cut: bool,
        f: impl FnOnce(&mut Self) -> std::result::Result<(), ActionError>,
    ) -> std::result::Result<(), ActionError> {
        let rec = if cut { self.recording.clone() } else { None };
        if let Some(r) = &rec {
            r.cut();
        }
        let out = f(self);
        if let Some(r) = &rec {
            r.resume();
        }
        out
    }

    fn wait_until(&mut self, until: WaitCondition, value: &str, t: Duration) -> std::result::Result<(), ActionError> {
        match until {
            WaitCondition::Visible => self.locate(value, ErrorField::Selector, t).map(|_| ()),
            WaitCondition::Text => {
                let sel = format!("text=\"{}\"", value.replace('"', "\\\""));
                self.locate(&sel, ErrorField::Selector, t).map(|_| ())
            }
            WaitCondition::Hidden => {
                let end = Instant::now() + t;
                loop {
                    let h = self.dump().map_err(fail)?;
                    let n = select::query(&h, self.screen, value).map_err(fail)?.len();
                    if n == 0 {
                        return Ok(());
                    }
                    if Instant::now() >= end {
                        return Err(not_found(ErrorField::Selector, value, format!("{value} still shows after {}s", t.as_secs())));
                    }
                    self.pause(self.poll.as_secs_f64())?;
                }
            }
            // An app has no URL; its network is not ours to watch. A short settle stands in for idle.
            WaitCondition::NetworkIdle => self.pause(0.8),
            WaitCondition::Url => Err(failed("waitUntil url has no meaning in an Android app: wait for a view instead")),
        }
    }

    fn goto(&mut self, path: &str) -> std::result::Result<(), ActionError> {
        let p = path.trim();
        if p.is_empty() || p == "/" {
            self.launch().map_err(fail)?;
            return Ok(());
        }
        let url = self.app.deep_link(p).ok_or_else(|| {
            failed(format!("goto {p}: set app.scheme to open deep links, or use a full URL such as myapp://{}", p.trim_start_matches('/')))
        })?;
        let quoted = format!("'{}'", url.replace('\'', "'\\''"));
        self.shell
            .shell(&format!("am start -W -a android.intent.action.VIEW -d {quoted} {}", self.app.id))
            .map_err(fail)?;
        self.wait_for_app().map_err(fail)?;
        self.pause(SETTLE)
    }

    /// Empties the focused text field.
    fn clear_focused(&mut self) -> std::result::Result<(), ActionError> {
        let h = self.dump().map_err(fail)?;
        let len = h.focused().map_or(0, |n| n.text.chars().count());
        if len == 0 {
            return Ok(());
        }
        // To the end, then one Delete per character (a field showing its hint gets a few harmless extra ones).
        let dels = vec!["67"; len.min(200)].join(" ");
        self.input(&format!("keyevent 123 {dels}"))
    }

    fn type_text(&self, text: &str) -> std::result::Result<(), ActionError> {
        if text.is_empty() {
            return Ok(());
        }
        if !self.paced {
            return self.input(&format!("text {}", input_text_arg(text).map_err(fail)?));
        }
        // Filming: word by word, so the viewer sees it being typed.
        let mut first = true;
        for word in text.split(' ') {
            if !first {
                self.input("keyevent 62")?;
            }
            first = false;
            if !word.is_empty() {
                self.input(&format!("text {}", input_text_arg(word).map_err(fail)?))?;
                self.pause(0.12)?;
            }
        }
        Ok(())
    }

    fn press(&self, combo: &str) -> std::result::Result<(), ActionError> {
        let key = combo.rsplit('+').next().filter(|k| !k.is_empty()).unwrap_or(combo);
        if combo.len() > key.len() && combo != "+" {
            return Err(failed(format!("press {combo}: key combinations are not supported on Android; press one key")));
        }
        match keycode(key) {
            Some(code) => self.input(&format!("keyevent {code}")),
            None if key.chars().count() == 1 => self.input(&format!("text {}", input_text_arg(key).map_err(fail)?)),
            None => Err(failed(format!("press {key}: unknown key on Android"))),
        }
    }

    /// Swipes the content up by `by` px (negative: down), within the middle of the screen.
    fn scroll_by(&self, by: f64) -> std::result::Result<(), ActionError> {
        let (w, h) = self.screen;
        let x = w / 2.0;
        let span = by.abs().min(h * 0.6);
        let (y1, y2) = if by >= 0.0 { (h * 0.75, h * 0.75 - span) } else { (h * 0.25, h * 0.25 + span) };
        self.input(&format!("swipe {x:.0} {y1:.0} {x:.0} {y2:.0} {SWIPE_MS}"))?;
        self.pause(0.3)
    }

    /// Swipes until `selector` is on screen; whichever way finds it (down first).
    fn scroll_to(&mut self, selector: &str) -> std::result::Result<(), ActionError> {
        let step = self.screen.1 * 0.45;
        for dir in [1.0, -1.0] {
            for _ in 0..MAX_SCROLLS {
                let h = self.dump().map_err(fail)?;
                let hits = select::query(&h, self.screen, selector).map_err(fail)?;
                if let Some(&i) = hits.first() {
                    let n = &h.nodes[i];
                    self.found = Some((ErrorField::Selector, select::fingerprint(n)));
                    self.last_box = Some(n.bounds);
                    return Ok(());
                }
                self.scroll_by(step * dir)?;
            }
        }
        Err(not_found(ErrorField::Selector, selector, format!("{selector}: not found after scrolling both ways")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A device that answers from a fixture and records every command.
    struct Fake {
        xml: Arc<Mutex<String>>,
        log: Arc<Mutex<Vec<String>>>,
    }

    impl Shell for Fake {
        fn adb(&self, args: &[&str]) -> Result<Vec<u8>> {
            let line = args.join(" ");
            self.log.lock().unwrap().push(line.clone());
            if line == "exec-out uiautomator dump /dev/tty" {
                return Ok(self.xml.lock().unwrap().clone().into_bytes());
            }
            if line == "shell wm size" {
                return Ok(b"Physical size: 1080x2400\n".to_vec());
            }
            Ok(vec![])
        }
    }

    fn driver() -> (AndroidDriver, Arc<Mutex<Vec<String>>>, Arc<Mutex<String>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let xml = Arc::new(Mutex::new(include_str!("../tests/fixtures/shop.xml").to_string()));
        let app = AppConfig { id: "com.example.shop".into(), scheme: Some("shop".into()), ..AppConfig::default() };
        let mut o = DriverOptions::new(app);
        o.timeout = Duration::from_millis(300);
        o.poll = Duration::from_millis(10);
        let d = AndroidDriver::new(Box::new(Fake { xml: xml.clone(), log: log.clone() }), o).unwrap();
        (d, log, xml)
    }

    fn inputs(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
        log.lock().unwrap().iter().filter(|l| l.starts_with("shell input") || l.starts_with("shell am")).cloned().collect()
    }

    fn click(sel: &str) -> Action {
        Action::Click { selector: sel.into(), fingerprint: None, at: None, wait_for: None, modifiers: None, double: None }
    }

    #[test]
    fn reads_the_screen_size() {
        assert_eq!(parse_wm_size("Physical size: 1080x2400\nOverride size: 720x1600"), Some((720.0, 1600.0)));
        assert_eq!(driver().0.screen, (1080.0, 2400.0));
    }

    #[test]
    fn click_taps_the_centre_and_captures_a_fingerprint() {
        let (mut d, log, _) = driver();
        d.perform(&click("text=\"Pay now\"")).unwrap();
        assert_eq!(inputs(&log), vec!["shell input tap 540 2175"]);
        let (field, fp) = d.take_found().unwrap();
        assert_eq!(field, ErrorField::Selector);
        assert_eq!(fp.test_id.as_deref(), Some("pay"));
        assert_eq!(fp.role.as_deref(), Some("button"));
    }

    #[test]
    fn a_missing_target_is_not_found_on_its_selector() {
        let (mut d, _, _) = driver();
        let e = d.perform(&click("text=Checkout")).unwrap_err();
        assert_eq!((e.kind, e.field, e.selector.as_deref()), (ErrorKind::NotFound, Some(ErrorField::Selector), Some("text=Checkout")));
    }

    #[test]
    fn fill_taps_clears_and_types() {
        let (mut d, log, xml) = driver();
        // The field is focused once tapped and shows "Email" (its hint): five Deletes.
        let focused = xml.lock().unwrap().replace(
            "resource-id=\"com.example.shop:id/email\" class=\"android.widget.EditText\" package=\"com.example.shop\" content-desc=\"\" clickable=\"true\" enabled=\"true\" focused=\"false\"",
            "resource-id=\"com.example.shop:id/email\" class=\"android.widget.EditText\" package=\"com.example.shop\" content-desc=\"\" clickable=\"true\" enabled=\"true\" focused=\"true\"",
        );
        *xml.lock().unwrap() = focused;
        let fill = Action::Fill { selector: "id=email".into(), value: "ana@x.dev o'k".into(), fingerprint: None, at: None, wait_for: None };
        d.perform(&fill).unwrap();
        assert_eq!(
            inputs(&log),
            vec!["shell input tap 540 1625", "shell input keyevent 123 67 67 67 67 67", "shell input text ana@x.dev%so\\'k"]
        );
    }

    #[test]
    fn press_back_goto_deep_link_and_scroll() {
        let (mut d, log, _) = driver();
        d.perform(&Action::Press { key: "Back".into(), selector: None, fingerprint: None, at: None, wait_for: None }).unwrap();
        d.perform(&Action::Goto { path: "/orders/7".into() }).unwrap();
        d.perform(&Action::Scroll { by: Some(600.0), selector: None, fingerprint: None, at: None, wait_for: None }).unwrap();
        assert_eq!(
            inputs(&log),
            vec![
                "shell input keyevent 4",
                "shell am start -W -a android.intent.action.VIEW -d 'shop://orders/7' com.example.shop",
                "shell input swipe 540 1800 540 1200 450",
            ]
        );
    }

    #[test]
    fn hover_select_and_combos_are_refused() {
        let (mut d, _, _) = driver();
        assert!(d.perform(&Action::Hover { selector: "#a".into(), fingerprint: None, at: None, wait_for: None }).is_err());
        let e = d.perform(&Action::Press { key: "Control+a".into(), selector: None, fingerprint: None, at: None, wait_for: None }).unwrap_err();
        assert!(e.message.contains("combinations"), "{}", e.message);
    }

    #[test]
    fn wait_until_hidden_and_text() {
        let (mut d, _, _) = driver();
        let hidden = Action::WaitUntil { until: WaitCondition::Hidden, value: Some("text=Hidden below".into()), timeout: Some(1.0), cut: None };
        d.perform(&hidden).unwrap();
        let text = Action::WaitUntil { until: WaitCondition::Text, value: Some("Pay later".into()), timeout: Some(1.0), cut: None };
        d.perform(&text).unwrap();
        let never = Action::WaitUntil { until: WaitCondition::Visible, value: Some("text=Receipt".into()), timeout: Some(0.1), cut: None };
        assert_eq!(d.perform(&never).unwrap_err().kind, ErrorKind::NotFound);
    }
}
