//! The Studio's Demo jobs: planning, recording (Takes filmed, Repairs decided by the author), Narration clips and
//! rendering. Port of `packages/studio/server/pipelines.ts`.
//!
//! Each job body runs on its job's thread and reports through the [`JobCtx`]. The Demo's files on disk are the record
//! of what it is; every change is announced on the bus so open views follow.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use d2d_api::{
    ClipInfo, DemoId, DemoState, Plan, ProjectId, RecordRunView, RepairProposal, RunFailure, ServerEvent, SetupStatus,
    Step, StepStatus, TimelineEntry,
};
use d2d_media::{Clip, Failure, RecordReport, Recording, render_report};
use d2d_types::config::{
    BrowserConfig, DEFAULT_OUT_WIDTH, DEFAULT_REPAIR_ATTEMPTS, DEFAULT_VIEWPORT, ProjectConfig, VoiceConfig,
};
use d2d_types::ledger::{self, Baseline, Entry, Kind, Outcome, load_baseline};
use d2d_types::util::{Cancel, Log};
use d2d_types::error::Ctx;
use d2d_types::{Error, Result};

use crate::engine::{
    AppliedRepair, Engine, PlanRequest, PlanSource, RecordObserver, RecordProgress, RecordRequest, RepairDecision,
    SessionSettings, TargetApp,
};
use crate::jobs::{Bus, JobCtx, JobFn};
use crate::store::{
    demo_detail, demo_dir, list_demos, project_summary, read_meta, read_plan, require_config, save_plan, set_state,
    pad, takes_of, write_meta, takes_dir,
};
use crate::takes::{prune_takes, take_shots, takes_signature};
use crate::util::{Fail, first_line, lock, now, random_hex, slug};

/// Shared state of the Studio's pipelines: the engine, the bus, the running Target Apps and the pending Repair
/// decisions.
pub struct Env {
    pub engine: Arc<dyn Engine>,
    pub bus: Arc<Bus>,
    apps: Mutex<HashMap<String, RunningApp>>,
    decisions: Mutex<HashMap<DemoId, mpsc::Sender<bool>>>,
}

/// A Target App the Studio started for a project; it keeps running until its url/start change or the Studio stops.
struct RunningApp {
    app: Box<dyn TargetApp>,
    /// The url and start command it was started for.
    key: (String, String),
}

impl Env {
    pub fn new(engine: Arc<dyn Engine>, bus: Arc<Bus>) -> Self {
        Env { engine, bus, apps: Mutex::new(HashMap::new()), decisions: Mutex::new(HashMap::new()) }
    }

    /// Stops every running Target App (the Studio is closing).
    pub fn stop_apps(&self) {
        let apps: Vec<RunningApp> = lock(&self.apps).drain().map(|(_, r)| r).collect();
        for r in apps {
            r.app.stop();
        }
    }

    /// Answers the Repair decision the Demo's run is waiting on. `false` when none waits.
    pub fn decide(&self, did: &str, accept: bool) -> bool {
        let tx = lock(&self.decisions).remove(did);
        match tx {
            Some(tx) => tx.send(accept).is_ok(),
            None => false,
        }
    }

    /// Stops the Target App of one project, if the Studio started one (its url or start changed, or the project was unlinked).
    pub fn stop_app(&self, repo: &str) {
        let app = lock(&self.apps).remove(repo);
        if let Some(r) = app {
            r.app.stop();
        }
    }

    /// Whether a Repair decision is waiting for this Demo (its run is paused on it).
    pub fn decision_waiting(&self, did: &str) -> bool {
        lock(&self.decisions).contains_key(did)
    }
}

/// A Demo a job works on: everything a job body needs to find it and report on it.
#[derive(Clone)]
pub struct DemoRef {
    pub env: Arc<Env>,
    pub pid: ProjectId,
    pub did: DemoId,
    pub repo: String,
    pub dir: PathBuf,
}

impl DemoRef {
    pub fn new(env: Arc<Env>, pid: ProjectId, did: DemoId, repo: String) -> Self {
        let dir = demo_dir(&pid, &did);
        DemoRef { env, pid, did, repo, dir }
    }
}

/// Where the planner's own Plan is kept for this Demo.
fn baseline_file(r: &DemoRef) -> PathBuf {
    r.dir.join("planned.json")
}

/// A ledger line for a job of this Demo that started at `started`. The planner is the one that wrote the Plan.
fn ledger_entry(r: &DemoRef, kind: Kind, outcome: Outcome, plan: &Plan, started: Instant) -> Entry {
    let mut e = Entry::new(kind, outcome, "studio", &r.did);
    e.provider = load_baseline(&baseline_file(r)).map(|b| b.provider);
    e.steps = plan.steps.len() as u32;
    e.wall_ms = Some(started.elapsed().as_millis() as u64);
    e
}

/// How a job body ends early. `Kept` leaves the Demo in the state the body set and fails the job with its message
/// (`KeptState` in the TS). `Err` is any other failure: the Demo is marked 'error' before the job fails.
enum Stop {
    Kept(String),
    Err(Error),
}

impl From<Error> for Stop {
    fn from(e: Error) -> Self {
        Stop::Err(e)
    }
}

impl From<Fail> for Stop {
    fn from(f: Fail) -> Self {
        Stop::Err(Error::new(f.0.message))
    }
}

fn fail_error(f: Fail) -> Error {
    Error::new(f.0.message)
}

/// Pushes the Demo and its Project to every open view.
pub fn announce(env: &Env, pid: &str, repo: &str, dir: &Path) -> Result<()> {
    env.bus.send(&ServerEvent::Demo { demo: Box::new(demo_detail(pid, dir, || env.engine.default_planner()).map_err(fail_error)?) });
    env.bus.send(&ServerEvent::Project { project: project_summary(repo)? });
    Ok(())
}

/// Effective settings for a Demo: project config, defaults, and the Demo's own Auth Profile.
pub struct Effective {
    pub browser: BrowserConfig,
    pub session: SessionSettings,
    pub out_width: u32,
    pub attempts: u32,
    pub voice: VoiceConfig,
}

pub fn effective(c: &ProjectConfig, dir: &Path) -> Result<Effective> {
    let meta = read_meta(dir)?;
    Ok(Effective {
        browser: c.browser.clone().unwrap_or_default(),
        session: SessionSettings {
            viewport: c.viewport.clone().unwrap_or(DEFAULT_VIEWPORT),
            auth_profile: meta.auth_profile.or_else(|| c.auth_profile.clone()),
        },
        out_width: c.out_width.unwrap_or(DEFAULT_OUT_WIDTH),
        attempts: c.repair_attempts.unwrap_or(DEFAULT_REPAIR_ATTEMPTS),
        voice: c.voice.clone().unwrap_or_else(d2d_media::default_voice),
    })
}

/// Starts (or reuses) the project's Target App. It keeps running until the Studio stops or its url/start change.
/// The lock is held across the start, so two jobs cannot start the same app twice.
pub fn ensure_app(env: &Env, repo: &str, c: &ProjectConfig, log: &Log, cancel: &Cancel) -> Result<()> {
    let key = (c.url.clone(), c.start.clone().unwrap_or_default());
    let mut apps = lock(&env.apps);
    if let Some(running) = apps.get(repo) {
        if running.key == key {
            return Ok(());
        }
    }
    if let Some(running) = apps.remove(repo) {
        log("• The Target App settings changed; restarting it");
        running.app.stop();
    }
    let app = env.engine.start_target_app(&c.url, c.start.as_deref(), Path::new(repo), log, cancel)?;
    apps.insert(repo.to_string(), RunningApp { app, key });
    Ok(())
}

/// The config on disk changed: every open view of this project and its Demos is refreshed from it. A Demo that
/// cannot be read is skipped; it is reported when it is opened.
pub fn config_changed(env: &Env, repo: &str) -> Result<()> {
    env.bus.send(&ServerEvent::Project { project: project_summary(repo)? });
    let pid = crate::store::project_id(repo);
    for d in list_demos(&pid)? {
        if let Ok(detail) = demo_detail(&pid, &demo_dir(&pid, &d.id), || env.engine.default_planner()) {
            env.bus.send(&ServerEvent::Demo { demo: Box::new(detail) });
        }
    }
    Ok(())
}

/// Runs `body`. A `Kept` stop only fails the job; any other failure marks the Demo 'error' with its first line first.
fn guarded(r: &DemoRef, ctx: &JobCtx, body: impl FnOnce() -> std::result::Result<(), Stop>) -> Result<()> {
    match body() {
        Ok(()) => Ok(()),
        Err(Stop::Kept(msg)) => Err(Error::new(msg)),
        Err(Stop::Err(e)) => {
            let msg = e.to_string();
            // The failure reported is the job's; a problem recording or announcing it is logged, not substituted.
            if let Err(err) = set_state(&r.dir, DemoState::Error, Some(first_line(&msg))) {
                ctx.log(&format!("Could not mark the Demo as failed: {err}"));
            }
            if let Err(err) = announce(&r.env, &r.pid, &r.repo, &r.dir) {
                ctx.log(&format!("Could not refresh the Demo: {err}"));
            }
            Err(e)
        }
    }
}

// ---- planning ----

/// Plans a Demo from commits, the uncommitted work, or a Brief. The Plan replaces the Demo's Plan and marks it a draft.
pub fn plan_job(r: DemoRef, source: PlanSource, hint: Option<String>) -> JobFn {
    Box::new(move |ctx: &JobCtx| guarded(&r, ctx, || plan_body(&r, ctx, &source, hint.as_deref())))
}

fn plan_body(r: &DemoRef, ctx: &JobCtx, source: &PlanSource, hint: Option<&str>) -> std::result::Result<(), Stop> {
    let c = require_config(&r.repo)?;
    let planner = r.env.engine.planner_id(&c)?;
    let engine = r.env.engine.as_ref();
    let repo = Path::new(&r.repo);
    let planned = match source {
        PlanSource::Brief(_) => {
            // No code to read: the planner sees the start page as the viewer will.
            ensure_app(&r.env, &r.repo, &c, &ctx.log_sink(), ctx.cancel())?;
            ctx.check()?;
            let e = effective(&c, &r.dir)?;
            ctx.log(&format!("Reading {} …", c.url));
            let page = engine.snapshot_page(&e.browser, &e.session, &c.url, ctx.cancel())?;
            ctx.check()?;
            ctx.log(&format!("Planning from the Brief with {planner} …"));
            engine.plan(&PlanRequest { repo, config: &c, source, hint, page: Some(&page) }, &ctx.log_sink(), ctx.cancel())?
        }
        _ => engine.plan(&PlanRequest { repo, config: &c, source, hint, page: None }, &ctx.log_sink(), ctx.cancel())?,
    };
    ctx.check()?;
    save_plan(&r.dir, &planned.plan)?;
    // The planner's own Plan is kept beside the Demo so `stats` can count the edits made before it was rendered.
    let baseline = Baseline { provider: planned.planner.clone(), plan: planned.plan.clone() };
    if let Err(e) = ledger::save_baseline(&baseline_file(r), &baseline) {
        ctx.log(&format!("Could not keep the planner's Plan for `stats`: {e}"));
    }
    let mut entry = Entry::new(Kind::Plan, Outcome::Planned, "studio", &r.did);
    entry.provider = Some(planned.planner.clone());
    entry.steps = planned.plan.steps.len() as u32;
    ledger::record(&entry);
    let mut meta = read_meta(&r.dir)?;
    meta.title = planned.plan.title.clone();
    write_meta(&r.dir, &meta)?;
    set_state(&r.dir, DemoState::Draft, None)?;
    announce(&r.env, &r.pid, &r.repo, &r.dir)?;
    Ok(())
}

// ---- recording ----

/// The run view a recording starts from (`newRun` in the TS): the Steps up to the last target wait to be filmed or
/// replayed, the rest are idle.
fn new_run(plan: &Plan, targets: &[usize]) -> RecordRunView {
    let last = targets.iter().max().copied();
    let steps = (0..plan.steps.len())
        .map(|i| if targets.contains(&i) || last.is_some_and(|l| i < l) { StepStatus::Pending } else { StepStatus::Idle })
        .collect();
    RecordRunView {
        targets: targets.iter().map(|&i| i as u32).collect(),
        steps,
        setup: SetupStatus::Pending,
        failure: None,
        fingerprint_fixes: Vec::new(),
        repairs: Vec::new(),
        proposal: None,
        passed: None,
        at: now(),
    }
}

/// Films `steps` into Takes, replaying the Steps between them unfilmed. A failing Step waits for a Repair decision.
pub fn record_job(r: DemoRef, steps: Vec<usize>) -> JobFn {
    Box::new(move |ctx: &JobCtx| guarded(&r, ctx, || record_body(&r, ctx, &steps)))
}

fn record_body(r: &DemoRef, ctx: &JobCtx, steps: &[usize]) -> std::result::Result<(), Stop> {
    let c = require_config(&r.repo)?;
    let mut plan = match read_plan(&r.dir)? {
        Some(p) if !p.steps.is_empty() => p,
        _ => return Err(Error::new("The Plan has no Steps to record").into()),
    };
    let s = effective(&c, &r.dir)?;
    let fresh = new_run(&plan, steps);
    let mut meta = read_meta(&r.dir)?;
    meta.state = DemoState::Recording;
    meta.run = Some(fresh.clone());
    meta.error = None;
    write_meta(&r.dir, &meta)?;
    announce(&r.env, &r.pid, &r.repo, &r.dir)?;

    let started = Instant::now();
    match record_films(r, ctx, &c, &s, &mut plan, steps, &fresh) {
        Ok(report) => {
            // The run's outcome is on the Demo whether or not it passed; a failed run ends the job with its reason.
            let mut entry = ledger_entry(r, Kind::Film, if report.passed { Outcome::Rendered } else { Outcome::Failed }, &plan, started);
            report.note_in(&mut entry);
            ledger::record(&entry);
            let mut v = current_run(r, &fresh)?;
            v.passed = Some(report.passed);
            v.fingerprint_fixes = report.fingerprint_fixes.clone();
            v.failure = report.failure.as_ref().map(run_failure);
            v.proposal = None;
            let mut m = read_meta(&r.dir)?;
            m.run = Some(RecordRunView { at: now(), ..v });
            m.state = DemoState::Draft; // what it is now follows from the Takes
            m.updated_at = now();
            write_meta(&r.dir, &m)?;
            announce(&r.env, &r.pid, &r.repo, &r.dir)?;
            if !report.passed {
                let message = match &report.failure {
                    Some(f) => {
                        let at = if f.step < 0 { "Setup".to_string() } else { format!("Step {}", f.step + 1) };
                        format!("{at} could not be filmed: {}", f.error)
                    }
                    None => report.repair_error.clone().unwrap_or_else(|| "Filming stopped".to_string()),
                };
                return Err(Stop::Kept(message));
            }
            Ok(())
        }
        Err(e) if crate::engine::is_cancelled(&e) => {
            ledger::record(&ledger_entry(r, Kind::Film, Outcome::Abandoned, &plan, started));
            let mut m = read_meta(&r.dir)?;
            m.state = DemoState::Draft;
            if let Some(run) = m.run.as_mut() {
                run.proposal = None;
            }
            write_meta(&r.dir, &m)?;
            announce(&r.env, &r.pid, &r.repo, &r.dir)?;
            Err(Stop::Kept("Cancelled".to_string()))
        }
        Err(e) => {
            ledger::record(&ledger_entry(r, Kind::Film, Outcome::Failed, &plan, started));
            Err(e.into())
        }
    }
}

/// Runs the engine's recording and stores what it changed on the Plan. Returns the engine's account of the run.
fn record_films(
    r: &DemoRef,
    ctx: &JobCtx,
    c: &ProjectConfig,
    s: &Effective,
    plan: &mut Plan,
    steps: &[usize],
    fresh: &RecordRunView,
) -> Result<RecordReport> {
    ensure_app(&r.env, &r.repo, c, &ctx.log_sink(), ctx.cancel())?;
    // Without a planner there is no Repair: the run still films, and a failing Step ends it.
    let (repair, planner) = match r.env.engine.planner_id(c) {
        Ok(id) => (true, id),
        Err(e) => {
            ctx.log(&format!("No planner, so no Repair: {}", first_line(&e.to_string())));
            (false, String::new())
        }
    };
    let observer = Observer {
        r,
        ctx,
        fresh: fresh.clone(),
        planner,
        voice: s.voice.clone(),
        total: steps.len(),
        filmed: AtomicU32::new(0),
        error: Mutex::new(None),
    };
    ctx.log(&format!(
        "• Recording {} ({:?}): filming {} Step{} …",
        c.url,
        s.browser.source,
        steps.len(),
        if steps.len() == 1 { "" } else { "s" }
    ));
    ctx.progress(0, steps.len() as u32, Some("Narrating"));
    let takes = takes_dir(&r.dir);
    let req = RecordRequest {
        repo: Path::new(&r.repo),
        config: c,
        browser: &s.browser,
        session: &s.session,
        takes_dir: &takes,
        steps,
        out_width: s.out_width,
        attempts: s.attempts,
        repair,
    };
    let report = r.env.engine.record(&req, plan, &observer, &ctx.log_sink(), ctx.cancel())?;
    // A Cancel during a Repair decision stops the run here, before anything is saved (the TS throws `Cancelled`).
    ctx.check()?;
    // The observer cannot return its failures; the first one is raised now that the engine has stopped.
    observer.into_error()?;
    save_plan(&r.dir, plan)?;
    prune_takes(&takes, plan)?;
    fs::write(r.dir.join("report.md"), render_report(plan, &report)).ctx("writing report.md")?;
    Ok(report)
}

fn run_failure(f: &Failure) -> RunFailure {
    RunFailure { step: f.step as i32, action: f.action as u32, error: f.error.clone(), url: f.url.clone() }
}

/// The Demo's run view as stored, or the fresh one when none is stored yet.
fn current_run(r: &DemoRef, fresh: &RecordRunView) -> Result<RecordRunView> {
    Ok(read_meta(&r.dir)?.run.unwrap_or_else(|| fresh.clone()))
}

/// The Studio's side of a recording run: stores its progress on the Demo, pauses it for Repair decisions and
/// synthesizes the Narration clips.
///
/// The engine's callbacks cannot return errors. The first failure is kept, the engine is told to stop by the callback's
/// answer, and the run fails with it once the engine returns.
struct Observer<'a> {
    r: &'a DemoRef,
    ctx: &'a JobCtx,
    fresh: RecordRunView,
    /// The planner's id: the one a Repair proposal is `by`.
    planner: String,
    voice: VoiceConfig,
    total: usize,
    filmed: AtomicU32,
    error: Mutex<Option<Error>>,
}

impl Observer<'_> {
    fn note(&self, r: Result<()>) {
        if let Err(e) = r {
            let mut slot = lock(&self.error);
            if slot.is_none() {
                *slot = Some(e);
            }
        }
    }

    fn into_error(self) -> Result<()> {
        match self.error.into_inner().unwrap_or_else(|p| p.into_inner()) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn save(&self, mut v: RecordRunView) -> Result<()> {
        v.at = now();
        let mut m = read_meta(&self.r.dir)?;
        m.run = Some(v);
        write_meta(&self.r.dir, &m)?;
        announce(&self.r.env, &self.r.pid, &self.r.repo, &self.r.dir)
    }

    fn run(&self) -> Result<RecordRunView> {
        current_run(self.r, &self.fresh)
    }

    fn on_progress(&self, p: &RecordProgress) -> Result<()> {
        let mut v = self.run()?;
        v.setup = p.setup.clone();
        v.steps = p.steps.clone();
        self.save(v)
    }

    fn on_taken(&self, plan: &Plan) -> Result<()> {
        self.filmed.fetch_add(1, Ordering::SeqCst);
        save_plan(&self.r.dir, plan)?; // Fingerprints and fixes the Take was filmed with
        announce(&self.r.env, &self.r.pid, &self.r.repo, &self.r.dir)
    }

    fn on_repaired(&self, rep: &AppliedRepair) -> Result<()> {
        let mut v = self.run()?;
        v.repairs.push(rep.clone());
        v.proposal = None;
        v.failure = None;
        self.save(v)
    }

    fn on_decide(&self, d: &RepairDecision) -> Result<bool> {
        let mut v = self.run()?;
        v.proposal = Some(RepairProposal {
            step: d.step,
            before: d.before.clone(),
            after: d.after.clone(),
            by: self.planner.clone(),
        });
        v.failure = Some(RunFailure {
            step: d.failure.step as i32,
            action: d.failure.action as u32,
            error: d.failure.error.clone(),
            url: d.failure.url.clone(),
        });
        let mut m = read_meta(&self.r.dir)?;
        m.state = DemoState::NeedsRepairDecision;
        v.at = now();
        m.run = Some(v);
        write_meta(&self.r.dir, &m)?;
        announce(&self.r.env, &self.r.pid, &self.r.repo, &self.r.dir)?;
        self.ctx.waiting(true, Some("Waiting for your Repair decision"));

        let (tx, rx) = mpsc::channel();
        lock(&self.r.env.decisions).insert(self.r.did.clone(), tx);
        let accept = wait_decision(&rx, self.ctx.cancel());
        lock(&self.r.env.decisions).remove(&self.r.did);
        if self.ctx.cancel().is_cancelled() {
            // Cancelled during the decision: the engine sees the flag and stops instead of applying the Repair.
            return Ok(false);
        }
        self.ctx.waiting(false, Some(if accept { "Repair accepted; filming again" } else { "Repair rejected" }));
        set_state(&self.r.dir, DemoState::Recording, None)?;
        Ok(accept)
    }
}

/// Blocks until the author answers, or returns `false` once the job is cancelled.
fn wait_decision(rx: &mpsc::Receiver<bool>, cancel: &Cancel) -> bool {
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(accept) => return accept,
            Err(RecvTimeoutError::Timeout) => {
                if cancel.is_cancelled() {
                    return false;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

impl RecordObserver for Observer<'_> {
    fn narrate(&self, i: usize, step: &Step) -> Result<Clip> {
        clip_for(self.r.env.engine.as_ref(), &self.r.dir, i, &step.narration, &self.voice)
    }

    fn progress(&self, p: &RecordProgress) {
        self.note(self.on_progress(p));
        let at = p.steps.iter().position(|s| matches!(s, StepStatus::Filming | StepStatus::Replaying));
        let message = at.map(|i| {
            let verb = if matches!(p.steps[i], StepStatus::Filming) { "Filming" } else { "Replaying" };
            format!("{verb} Step {}", i + 1)
        });
        self.ctx.progress(self.filmed.load(Ordering::SeqCst), self.total as u32, message.as_deref());
    }

    fn taken(&self, _i: usize, plan: &Plan) {
        self.note(self.on_taken(plan));
    }

    fn repaired(&self, r: &AppliedRepair) {
        self.note(self.on_repaired(r));
    }

    fn decide(&self, d: &RepairDecision) -> bool {
        match self.on_decide(d) {
            Ok(accept) => accept,
            Err(e) => {
                self.note(Err(e));
                false
            }
        }
    }
}

// ---- Narration clips ----

/// Synthesizes (or reuses) Step `i`'s Narration clip and records which text it was made from.
pub fn clip_for(engine: &dyn Engine, dir: &Path, i: usize, narration: &str, cfg: &VoiceConfig) -> Result<Clip> {
    let clips = dir.join("clips");
    fs::create_dir_all(&clips).ctx("creating the clips folder")?;
    let base = clips.join(format!("step-{}", pad(i)));
    let clip = engine.narrate_clip(cfg, narration, &base, &crate::store::narration_cache_dir())?;
    let file = clip.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let info = crate::store::ClipFile { file, duration: clip.duration, narration: narration.to_string() };
    crate::util::write_json(&clips.join(format!("step-{}.json", pad(i))), &info)?;
    Ok(clip)
}

/// A Step's Narration clip for the Studio to play, synthesized on demand.
pub fn voice_clip(env: &Env, repo: &str, dir: &Path, i: usize) -> std::result::Result<ClipInfo, Fail> {
    let c = require_config(repo)?;
    let plan = read_plan(dir)?;
    let step = plan.as_ref().and_then(|p| p.steps.get(i)).ok_or_else(|| Error::new(format!("There is no Step {}", i + 1)))?;
    let cfg = c.voice.clone().unwrap_or_else(d2d_media::default_voice);
    let clip = clip_for(env.engine.as_ref(), dir, i, &step.narration, &cfg)?;
    Ok(ClipInfo { url: crate::store::media_url(&clip.file), duration: clip.duration, narration: step.narration.clone() })
}

/// Every Step's Narration clip, in order. Cancellation is checked between clips.
fn all_clips(engine: &dyn Engine, ctx: &JobCtx, dir: &Path, plan: &Plan, cfg: &VoiceConfig) -> Result<Vec<Clip>> {
    let mut clips = Vec::with_capacity(plan.steps.len());
    for (i, s) in plan.steps.iter().enumerate() {
        ctx.check()?;
        ctx.progress(i as u32, plan.steps.len() as u32, Some(&format!("Narrating Step {}", i + 1)));
        clips.push(clip_for(engine, dir, i, &s.narration, cfg)?);
    }
    Ok(clips)
}

// ---- rendering ----

/// Joins every Step's Take with its Narration into the Demo. No browser: everything was filmed already.
pub fn render_job(r: DemoRef) -> JobFn {
    Box::new(move |ctx: &JobCtx| guarded(&r, ctx, || render_body(&r, ctx)))
}

fn render_body(r: &DemoRef, ctx: &JobCtx) -> std::result::Result<(), Stop> {
    let c = require_config(&r.repo)?;
    let plan = read_plan(&r.dir)?.ok_or_else(|| Error::new("The Demo has no Plan to render"))?;
    let s = effective(&c, &r.dir)?;
    set_state(&r.dir, DemoState::Rendering, None)?;
    announce(&r.env, &r.pid, &r.repo, &r.dir)?;
    let clips = all_clips(r.env.engine.as_ref(), ctx, &r.dir, &plan, &s.voice)?;
    let signature = takes_signature(&takes_of(&r.dir, &plan)?);
    let work = std::env::temp_dir().join(format!("diff2demo-studio-{}", random_hex(8)?));
    fs::create_dir_all(&work).ctx("creating the work folder")?;
    let started = Instant::now();
    let result = render_into(r, ctx, &plan, &clips, &signature, &work);
    // The work folder is removed whatever happened; the first failure is the one reported.
    let removed = fs::remove_dir_all(&work).ctx("removing the work folder");
    let outcome = if result.is_err() || removed.is_err() {
        if ctx.cancel().is_cancelled() { Outcome::Abandoned } else { Outcome::Failed }
    } else {
        Outcome::Rendered
    };
    let mut e = ledger_entry(r, Kind::Render, outcome, &plan, started);
    if outcome == Outcome::Rendered {
        e.demo_ms = read_meta(&r.dir).ok().and_then(|m| m.timeline).and_then(|t| t.last().map(|x| (x.end * 1000.0) as u64));
        e.edited_steps = load_baseline(&baseline_file(r)).map(|b| ledger::edited_steps(&b.plan, &plan));
    }
    ledger::record(&e);
    result?;
    removed?;
    announce(&r.env, &r.pid, &r.repo, &r.dir)?;
    Ok(())
}

fn render_into(r: &DemoRef, ctx: &JobCtx, plan: &Plan, clips: &[Clip], signature: &str, work: &Path) -> Result<()> {
    let n = plan.steps.len() as u32;
    ctx.progress(n, n + 1, Some("Joining the Takes"));
    let rec = r.env.engine.join_takes(plan, &takes_dir(&r.dir), clips, &work.join("recording.mp4"))?;
    ctx.check()?;
    ctx.progress(n, n + 1, Some("Writing outputs"));
    write_all(r, plan, &rec, clips, work, signature)
}

/// Writes the Demo, captions, Preview and Guide from the joined Takes; records them on the Demo.
fn write_all(r: &DemoRef, plan: &Plan, rec: &Recording, clips: &[Clip], work: &Path, signature: &str) -> Result<()> {
    let out = r.dir.join("out");
    match fs::remove_dir_all(&out) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(Error::new(format!("clearing the outputs: {e}"))),
    }
    fs::create_dir_all(&out).ctx("creating the outputs folder")?;
    let name = format!("{}.mp4", slug(&plan.title));
    let shots = take_shots(plan, &takes_dir(&r.dir))?;
    let files = r.env.engine.write_outputs(plan, rec, clips, &shots, &out.join(name), work)?;
    let mut m = read_meta(&r.dir)?;
    m.outputs = Some(files.iter().map(|f| f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect());
    m.timeline = Some(
        rec.timeline.iter().map(|t| TimelineEntry { start: t.start, end: t.end, duration: t.duration }).collect(),
    );
    m.rendered = Some(signature.to_string());
    m.state = DemoState::Draft; // follows from the Takes: 'rendered' while they stay as joined
    m.updated_at = now();
    m.error = None;
    write_meta(&r.dir, &m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decision_is_returned_when_it_arrives() {
        let (tx, rx) = mpsc::channel();
        tx.send(true).ok();
        assert!(wait_decision(&rx, &Cancel::new()));
    }

    #[test]
    fn a_cancel_while_waiting_rejects_the_repair() {
        let (_tx, rx) = mpsc::channel::<bool>();
        let cancel = Cancel::new();
        cancel.cancel();
        assert!(!wait_decision(&rx, &cancel));
    }
}
