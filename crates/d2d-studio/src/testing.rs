//! Scripted stand-ins for the engine, so the Studio's HTTP and job tests run without
//! Chromium, ffmpeg or an AI planner. Behind the `testing` feature: the release build never
//! links this module.
//!
//! The fake writes real files and real Takes (through `takes::save_takes`), so the job
//! pipelines and the persistence they touch are exercised for real; only the media and
//! browser work is faked.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::json;

use d2d_api::body::StepNarration;
use d2d_api::{Action, ChangedFile, LiveInput, LiveResult, LiveState, LiveTarget, PickVerb, Plan, Step, StepOrActions};
use d2d_media::{Clip, Failure, RecordReport, RepairRecord, Recording};
use d2d_types::config::{BrowserSource, PlannerConfig, ProjectConfig, Viewport, VoiceConfig};
use d2d_types::error::Ctx;
use d2d_types::plan::validate_plan;
use d2d_types::util::{Cancel, Log};
use d2d_types::{Error, Result};

use crate::engine::{
    ActOptions, Engine, LiveError, LiveOptions, LivePage, LiveResultOr, LoginWindow, NarrationRequest,
    PlanRequest, Planned, RecordObserver, RecordRequest, RepairDecision, Subscription, TargetApp,
};
use crate::takes::{self, Take};
use crate::util::now;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panicking test thread must not wedge the fake for the others.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes `bytes` to `path`, creating its folder.
fn put(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).ctx("creating a folder")?;
    }
    fs::write(path, bytes).ctx(format!("writing {}", path.display()))
}

/// A two-Step Plan: the default `FakeEngine::plan` returns.
pub fn fixture_plan() -> Plan {
    let v = json!({
        "version": 2, "title": "Fake Demo", "startPath": "/",
        "steps": [
            {"narration": "Open the page.", "actions": [{"action": "goto", "path": "/"}]},
            {"narration": "Click save.", "actions": [{"action": "click", "selector": "#save"}]}
        ]
    });
    validate_plan(&v, false).expect("the fixture Plan is valid")
}

/// The Failure a fake Record reports when it asks for a Repair decision.
pub fn fake_failure() -> Failure {
    Failure {
        step: 0,
        action: 0,
        error: "fake failure".into(),
        url: "http://fake.test/".into(),
        observation: String::new(),
    }
}

/// A teach window whose author has already shown the fixture Plan and pressed Done.
pub struct FakeTeachWindow {
    plan: Plan,
}

impl crate::engine::TeachWindow for FakeTeachWindow {
    fn status(&self) -> (usize, usize, bool) {
        (self.plan.steps.iter().map(|s| s.actions.len()).sum(), self.plan.steps.len(), true)
    }

    fn finish(&self, title: &str) -> Result<crate::engine::TaughtPlan> {
        let mut plan = self.plan.clone();
        plan.title = title.to_string();
        for s in &mut plan.steps {
            s.narration.clear();
        }
        Ok(crate::engine::TaughtPlan { plan, notes: vec!["cut where you pressed New Step".into()] })
    }

    fn cancel(&self) {}
}

/// Scripted engine. Set the public fields, then wrap in `Arc` and pass to `StudioOptions`.
#[derive(Default)]
pub struct FakeEngine {
    /// Commits `ordered_commits` returns.
    pub commits: Vec<String>,
    /// Files `uncommitted_files` returns.
    pub changed: Vec<ChangedFile>,
    /// The project `detect_project` finds; `None` means no project.
    pub project: Option<ProjectConfig>,
    /// The planner `default_planner` offers.
    pub planner: Option<PlannerConfig>,
    /// The Plan `plan` returns; `None` means `fixture_plan()`.
    pub plan: Option<Plan>,
    /// Text `snapshot_page` returns.
    pub snapshot: String,
    /// Make `record` ask for a Repair decision on Step 0 (`fake_failure`).
    pub ask_repair: bool,
    /// Operations that fail, with their message. Keys: "commits", "changed", "detect",
    /// "plan", "draft", "record", "narrate", "join", "outputs", "target", "login", "live", "rewrite", "import", "teach".
    pub fails: Mutex<Vec<(&'static str, String)>>,
    /// Every Live Page opened so far, so tests can drive it.
    pub pages: Mutex<Vec<Arc<FakeLivePage>>>,
    /// Target Apps stopped so far.
    pub stopped: Arc<AtomicUsize>,
    /// What the engine was asked to do, in order: `record:0,1`, `plan`, `join`, ...
    pub calls: Mutex<Vec<String>>,
}

impl FakeEngine {
    /// An engine that finds a project at `url`, with one commit and the fixture Plan.
    pub fn new(url: &str) -> Self {
        let project = serde_json::from_value(json!({ "url": url })).ok();
        Self {
            commits: vec!["c0ffee".into()],
            project,
            snapshot: "<fake page>".into(),
            ..Self::default()
        }
    }

    /// Makes `op` fail with `msg` from now on.
    pub fn fail(&self, op: &'static str, msg: &str) {
        lock(&self.fails).push((op, msg.to_string()));
    }

    fn check(&self, op: &'static str) -> Result<()> {
        match lock(&self.fails).iter().find(|(o, _)| *o == op) {
            Some((_, msg)) => Err(Error::new(msg.clone())),
            None => Ok(()),
        }
    }

    fn note(&self, call: impl Into<String>) {
        lock(&self.calls).push(call.into());
    }
}

impl Engine for FakeEngine {
    fn ordered_commits(&self, _repo: &Path, _revs: &[String]) -> Result<Vec<String>> {
        self.check("commits")?;
        Ok(self.commits.clone())
    }

    fn uncommitted_files(&self, _repo: &Path) -> Result<Vec<ChangedFile>> {
        self.check("changed")?;
        Ok(self.changed.clone())
    }

    fn detect_project(&self, repo: &Path) -> Result<ProjectConfig> {
        self.check("detect")?;
        self.project
            .clone()
            .ok_or_else(|| Error::new(format!("No project found in {}", repo.display())))
    }

    fn default_planner(&self) -> Option<PlannerConfig> {
        self.planner.clone()
    }

    fn planner_id(&self, _config: &ProjectConfig) -> Result<String> {
        Ok("fake".into())
    }

    fn snapshot_page(
        &self,
        _browser: &d2d_types::config::BrowserConfig,
        _session: &crate::engine::SessionSettings,
        _url: &str,
        _cancel: &Cancel,
    ) -> Result<String> {
        Ok(self.snapshot.clone())
    }

    fn plan(&self, _req: &PlanRequest, _log: &Log, _cancel: &Cancel) -> Result<Planned> {
        self.check("plan")?;
        self.note("plan");
        Ok(Planned {
            plan: self.plan.clone().unwrap_or_else(fixture_plan),
            planner: "fake".into(),
        })
    }

    fn draft_narration(&self, req: &NarrationRequest, _cancel: &Cancel) -> Result<Vec<StepNarration>> {
        self.check("draft")?;
        Ok(req
            .steps
            .iter()
            .map(|&i| StepNarration { step: i as u32, text: format!("Narration for step {i}.") })
            .collect())
    }

    fn rewrite(&self, req: &crate::engine::RewriteRequest, _log: &Log, _cancel: &Cancel) -> Result<crate::engine::Rewritten> {
        self.check("rewrite")?;
        self.note(format!("rewrite:{}", req.say));
        // The fake does what "skip the last Step" asks, whatever was said.
        let mut plan = req.plan.clone();
        let gone = plan.steps.pop();
        let changes = gone.iter().map(|s| format!("Removed Step {}: {}", plan.steps.len() + 1, s.narration)).collect();
        Ok(crate::engine::Rewritten { plan, changes })
    }

    fn import_plan(&self, name: &str, _text: &str, _base_url: &str) -> Result<crate::engine::ImportedPlan> {
        self.check("import")?;
        self.note(format!("import:{name}"));
        Ok(crate::engine::ImportedPlan {
            plan: self.plan.clone().unwrap_or_else(fixture_plan),
            source: "Playwright test".into(),
            notes: vec!["one thing was left out".into()],
        })
    }

    fn open_teach_window(&self, o: &crate::engine::TeachOptions) -> Result<Arc<dyn crate::engine::TeachWindow>> {
        self.check("teach")?;
        self.note(format!("teach:{}{}", o.start_path, if o.talk { ":talk" } else { "" }));
        Ok(Arc::new(FakeTeachWindow { plan: self.plan.clone().unwrap_or_else(fixture_plan) }))
    }

    fn record(
        &self,
        req: &RecordRequest,
        plan: &mut Plan,
        obs: &dyn RecordObserver,
        _log: &Log,
        _cancel: &Cancel,
    ) -> Result<RecordReport> {
        self.check("record")?;
        self.note(format!(
            "record:{}",
            req.steps.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")
        ));
        fs::create_dir_all(req.takes_dir).ctx("creating the Takes folder")?;
        let mut filmed = Vec::new();
        for &i in req.steps {
            let step: &Step = plan
                .steps
                .get(i)
                .ok_or_else(|| Error::new(format!("No Step {i} in the Plan")))?;
            let clip = obs.narrate(i, step)?;
            let file = format!("step-{i}.mp4");
            put(&req.takes_dir.join(&file), b"fake take")?;
            let mut set = takes::load_takes(req.takes_dir)?;
            set.takes.retain(|t| t.index != i);
            set.takes.push(Take {
                index: i,
                file,
                shot: None,
                length: clip.duration,
                start: 0.0,
                end: clip.duration,
                narration: clip.duration,
                step: takes::step_digest(step)?,
                before: takes::before_digest(plan, i)?,
                at: now(),
            });
            takes::save_takes(req.takes_dir, &set)?;
            obs.taken(i, plan);
            filmed.push(i);
        }
        let mut report = RecordReport { passed: true, filmed, ..RecordReport::default() };
        if self.ask_repair {
            let decision = RepairDecision {
                step: 0,
                before: StepOrActions::Actions(vec![]),
                after: StepOrActions::Actions(vec![]),
                failure: fake_failure(),
            };
            if obs.decide(&decision) {
                report.repairs.push(RepairRecord { step: 0, before: json!([]), after: json!([]), accepted: true });
            } else {
                report.passed = false;
                report.failure = Some(fake_failure());
            }
        }
        Ok(report)
    }

    fn narrate_clip(&self, _voice: &VoiceConfig, text: &str, base: &Path, _cache_dir: &Path) -> Result<Clip> {
        self.check("narrate")?;
        let file = base.with_extension("wav");
        put(&file, text.as_bytes())?;
        Ok(Clip { file, duration: (text.split_whitespace().count() as f64 * 0.5).max(0.5) })
    }

    fn join_takes(&self, _plan: &Plan, _takes_dir: &Path, _clips: &[Clip], out: &Path) -> Result<Recording> {
        self.check("join")?;
        self.note("join");
        put(out, b"fake recording")?;
        Ok(Recording { video_path: out.to_path_buf(), timeline: vec![] })
    }

    fn write_outputs(
        &self,
        _plan: &Plan,
        _rec: &Recording,
        _clips: &[Clip],
        _shots: &[Option<PathBuf>],
        out: &Path,
        _work_dir: &Path,
    ) -> Result<Vec<PathBuf>> {
        self.check("outputs")?;
        self.note("outputs");
        put(out, b"fake mp4")?;
        Ok(vec![out.to_path_buf()])
    }

    fn start_target_app(
        &self,
        _url: &str,
        _start: Option<&str>,
        _cwd: &Path,
        _log: &Log,
        _cancel: &Cancel,
    ) -> Result<Box<dyn TargetApp>> {
        self.check("target")?;
        Ok(Box::new(FakeTargetApp { stopped: self.stopped.clone() }))
    }

    fn open_login(&self, name: &str, _url: &str) -> Result<Box<dyn LoginWindow>> {
        self.check("login")?;
        Ok(Box::new(FakeLogin { name: name.to_string() }))
    }

    fn open_live_page(&self, o: &LiveOptions) -> Result<Arc<dyn LivePage>> {
        self.check("live")?;
        let page = Arc::new(FakeLivePage::new(o));
        lock(&self.pages).push(page.clone());
        Ok(page)
    }
}

struct FakeTargetApp {
    stopped: Arc<AtomicUsize>,
}

impl TargetApp for FakeTargetApp {
    fn stop(&self) {
        self.stopped.fetch_add(1, Ordering::SeqCst);
    }
}

/// Writes a placeholder Auth Profile file at the profile's path when saved.
struct FakeLogin {
    name: String,
}

impl LoginWindow for FakeLogin {
    fn wait_closed(&self) {}

    fn save(&self) -> Result<PathBuf> {
        let path = d2d_types::user::auth_profile_path(&self.name)?;
        put(&path, b"{}")?;
        Ok(path)
    }
}

#[derive(Default)]
struct Hooks {
    next: AtomicU64,
    frames: Mutex<Vec<(u64, Arc<dyn Fn(&[u8]) + Send + Sync>)>>,
    changes: Mutex<Vec<(u64, Arc<dyn Fn() + Send + Sync>)>>,
}

/// A Live Page with no browser behind it. Tests push frames and changes, and flip `busy`
/// to make every call answer `LiveError::Busy`.
pub struct FakeLivePage {
    viewport: Viewport,
    source: BrowserSource,
    url: Mutex<String>,
    state: Mutex<LiveState>,
    teach: Mutex<bool>,
    pub busy: std::sync::atomic::AtomicBool,
    hooks: Arc<Hooks>,
}

impl FakeLivePage {
    fn new(o: &LiveOptions) -> Self {
        Self {
            viewport: o.session.viewport.clone(),
            source: o.browser.source.clone(),
            url: Mutex::new(format!("{}{}", o.base_url.trim_end_matches('/'), o.start_path)),
            state: Mutex::new(LiveState::Live),
            teach: Mutex::new(false),
            busy: std::sync::atomic::AtomicBool::new(false),
            hooks: Arc::default(),
        }
    }

    /// Sends `bytes` to every frame subscriber, as the page's screencast would.
    pub fn push_frame(&self, bytes: &[u8]) {
        let cbs: Vec<_> = lock(&self.hooks.frames).iter().map(|(_, f)| f.clone()).collect();
        for cb in cbs {
            cb(bytes);
        }
    }

    /// Tells every change subscriber the page changed.
    pub fn push_change(&self) {
        let cbs: Vec<_> = lock(&self.hooks.changes).iter().map(|(_, f)| f.clone()).collect();
        for cb in cbs {
            cb();
        }
    }

    fn gate(&self) -> LiveResultOr<()> {
        if self.busy.load(Ordering::SeqCst) {
            Err(LiveError::Busy)
        } else {
            Ok(())
        }
    }

    fn result(&self) -> LiveResult {
        LiveResult { url: self.url(), taught: vec![], choose: None }
    }
}

impl LivePage for FakeLivePage {
    fn viewport(&self) -> Viewport {
        self.viewport.clone()
    }

    fn source(&self) -> BrowserSource {
        self.source.clone()
    }

    fn state(&self) -> LiveState {
        *lock(&self.state)
    }

    fn teach(&self) -> bool {
        *lock(&self.teach)
    }

    fn url(&self) -> String {
        lock(&self.url).clone()
    }

    fn on_frame(&self, cb: Box<dyn Fn(&[u8]) + Send + Sync>) -> Subscription {
        let id = self.hooks.next.fetch_add(1, Ordering::SeqCst);
        lock(&self.hooks.frames).push((id, Arc::from(cb)));
        let hooks = self.hooks.clone();
        Subscription::new(move || lock(&hooks.frames).retain(|(i, _)| *i != id))
    }

    fn on_change(&self, cb: Box<dyn Fn() + Send + Sync>) -> Subscription {
        let id = self.hooks.next.fetch_add(1, Ordering::SeqCst);
        lock(&self.hooks.changes).push((id, Arc::from(cb)));
        let hooks = self.hooks.clone();
        Subscription::new(move || lock(&hooks.changes).retain(|(i, _)| *i != id))
    }

    fn input(&self, _events: &[LiveInput]) -> LiveResultOr<LiveResult> {
        self.gate()?;
        Ok(self.result())
    }

    fn choose(&self, _value: &str) -> LiveResultOr<LiveResult> {
        self.gate()?;
        Ok(self.result())
    }

    fn navigate(&self, to: &str) -> LiveResultOr<LiveResult> {
        self.gate()?;
        *lock(&self.url) = to.to_string();
        self.push_change();
        Ok(self.result())
    }

    fn set_teach(&self, on: bool) -> LiveResultOr<LiveResult> {
        self.gate()?;
        *lock(&self.teach) = on;
        Ok(self.result())
    }

    fn hover(&self, _x: f64, _y: f64) -> LiveResultOr<Option<LiveTarget>> {
        self.gate()?;
        Ok(None)
    }

    fn pick(&self, x: f64, y: f64) -> LiveResultOr<LiveTarget> {
        self.gate()?;
        serde_json::from_value(json!({
            "box": {"x": x, "y": y, "width": 120.0, "height": 40.0},
            "selector": "#save",
            "alternatives": ["text=Save"],
            "fingerprint": {"role": "button", "name": "Save", "tag": "button", "box": {"x": x, "y": y, "width": 120.0, "height": 40.0}},
            "label": "button \"Save\"",
            "kind": "other"
        }))
        .map_err(|e| LiveError::Failed(e.to_string()))
    }

    fn copy_text(&self) -> LiveResultOr<String> {
        self.gate()?;
        Ok("fake copied text".into())
    }

    fn act(&self, _target: &LiveTarget, _verb: PickVerb, _o: &ActOptions) -> LiveResultOr<Action> {
        self.gate()?;
        serde_json::from_value(json!({"action": "click", "selector": "#save"}))
            .map_err(|e| LiveError::Failed(e.to_string()))
    }

    fn replay(&self, _plan: &Plan, _step: i32, _action: usize) -> LiveResultOr<()> {
        self.gate()?;
        Ok(())
    }

    fn snapshot(&self) -> Result<String> {
        Ok("<fake page>".into())
    }

    fn save_auth_profile(&self, _name: &str) -> LiveResultOr<()> {
        self.gate()?;
        Ok(())
    }

    fn freeze(&self, on: bool) -> Result<()> {
        *lock(&self.state) = if on { LiveState::Frozen } else { LiveState::Live };
        self.push_change();
        Ok(())
    }

    fn close(&self) -> Result<()> {
        *lock(&self.state) = LiveState::Closed;
        Ok(())
    }
}
