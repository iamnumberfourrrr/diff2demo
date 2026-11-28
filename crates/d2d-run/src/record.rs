//! Films a Plan's Steps into Takes in a real browser: the port of `recordTakes` in `takes.ts`.
//!
//! Each attempt is one browser session: replay the Steps before the last one to film (so the page is where the
//! Step expects it), film each wanted Step, store its Take. A failing Action is Repaired by the planner (at most
//! `attempts` times) and the run starts again. A target found again by its Fingerprint mid-take films that Step
//! again, with the fixed selector.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use d2d_ai::author::{self, Repair, Repairer};
use d2d_android::AndroidDriver;
use d2d_cdp::actor::{ActionError, Actor, ActorOptions, ErrorField, ErrorKind};
use d2d_cdp::browser::{SessionOptions, open_session};
use d2d_cdp::locate::{Target, capture_fingerprint};
use d2d_media::{Clip, Failure, FfmpegPath, RecordReport, RepairRecord, probe_video};
use d2d_types::config::BrowserConfig;
use d2d_types::device::Platform;
use d2d_types::plan::{Action, Fingerprint, Plan, Step};
use d2d_types::util::{Cancel, Log, now_iso, now_millis};
use d2d_types::{Error, Result, err};
use serde::Serialize;
use serde_json::{Value, to_value};

use crate::screen::{AppScreen, Screen, WebScreen};
use crate::takes::{Take, before_digest, load_takes, remove_take_files, save_takes, step_digest, take_statuses};

/// The video starts this long before the Step does, and holds this long after its Narration.
const LEAD_IN: f64 = 0.25;
const BREATH: f64 = 0.35;
const TAIL: f64 = 0.9;
/// A selector fixed by Fingerprint mid-take means filming that Step again; this bounds it.
const MAX_RETAKES: u32 = 3;

/// Where the Setup stands in a recording run (`RecordProgress.setup`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupState {
    Pending,
    Running,
    Passed,
    Failed,
}

/// What happens to each Step in a recording run (`TakeRunState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeRunState {
    Idle,
    Pending,
    Replaying,
    Replayed,
    Filming,
    Filmed,
    Failed,
    NotReached,
}

/// A Repair waiting for the author's decision (`RepairDecision`). `step` is -1 for the Setup.
#[derive(Clone, Debug, PartialEq)]
pub struct RepairDecision {
    pub step: i64,
    pub repair: RepairRecord,
    pub failure: Failure,
}

/// Progress of a recording run, for the Studio (`RecordProgress`).
#[derive(Clone, Debug, PartialEq)]
pub struct RecordProgress {
    pub setup: SetupState,
    pub steps: Vec<TakeRunState>,
    /// Present while a Repair waits for `decide`.
    pub proposal: Option<RepairDecision>,
}

/// Everything a recording run needs. Callbacks are borrowed so the caller keeps its own state (the Studio's
/// progress, the CLI's log) without the run owning it.
pub struct RecordOptions<'a> {
    pub browser: &'a BrowserConfig,
    /// Options for each browser session. Called once per session: a run opens one per Retake or Repair.
    pub session: &'a dyn Fn() -> SessionOptions,
    pub ffmpeg: &'a FfmpegPath,
    pub base_url: &'a str,
    pub out_width: u32,
    pub log: &'a Log,
    /// Takes directory.
    pub dir: &'a Path,
    /// Steps to film. Every Step before the last of them that is not filmed is replayed unfilmed.
    pub steps: &'a [usize],
    /// The Narration clip a Step is paced to. Asked again after a Repair changes the Step.
    pub narrate: &'a dyn Fn(usize, &Step) -> Result<Clip>,
    pub repairer: Option<&'a dyn Repairer>,
    /// Most Repairs in this run.
    pub attempts: u32,
    /// Cancel stops the run at once: it wakes sleeps and the Actor's waits mid-Step.
    pub cancel: &'a Cancel,
    pub on_progress: Option<&'a dyn Fn(&RecordProgress)>,
    /// After every new Take is stored (the Plan may carry new Fingerprints or fixes: save it).
    pub on_take: Option<&'a dyn Fn(&Plan, usize, &Take)>,
    /// Asked before a Repair is applied; false stops the run. Absent: auto-accept (CLI).
    pub decide: Option<&'a dyn Fn(&RepairDecision) -> bool>,
    /// Asked when a Repair is decided; `accepted` says what was done with it.
    pub on_repair: Option<&'a dyn Fn(&RepairRecord)>,
    /// Plans for an Android app: a driver for the device, with the app installed. Called once per session.
    pub open_app: Option<&'a dyn Fn() -> Result<AndroidDriver>>,
}

/// How an Action or a Step ends early. `Halt` stops the whole run (cancel, capture or Take-store errors, which are
/// not the Step's fault). `Retake` films the Step again. `Fail` is a Step failure: reported, and Repaired.
enum Stop {
    Halt(Error),
    Retake,
    Fail(Error),
}

/// What one browser session produced.
struct RunResult {
    failure: Option<Failure>,
    /// Set when the failure is a Fingerprint fix mid-take: film that Step again.
    retake: Option<i64>,
    states: Vec<TakeRunState>,
    filmed: Vec<usize>,
    fixes: Vec<String>,
}

/// Films `o.steps` into Takes, Repairing a failing Step (at most `o.attempts` times) and filming it again.
/// Mutates `plan`: Fingerprints, Fingerprint fixes and accepted Repairs. Returns `Err` only for stops that are not
/// Step failures (cancel, the browser or ffmpeg not starting, a Take that cannot be stored).
pub fn record_takes(plan: &mut Plan, o: &RecordOptions) -> Result<RecordReport> {
    let mut todo: BTreeSet<usize> = o.steps.iter().copied().filter(|&i| i < plan.steps.len()).collect();
    let mut report = RecordReport::default();
    if todo.is_empty() {
        report.passed = true;
        return Ok(report);
    }
    let mut retakes: HashMap<i64, u32> = HashMap::new();
    let mut repairs = 0u32;
    loop {
        o.cancel.check()?;
        let run = film_run(plan, &mut todo, o)?;
        report.filmed.extend(run.filmed);
        report.fingerprint_fixes.extend(run.fixes);
        let Some(failure) = run.failure else {
            report.passed = true;
            return Ok(report);
        };
        if let Some(step) = run.retake {
            let n = retakes.entry(step).or_insert(0);
            *n += 1;
            if *n <= MAX_RETAKES {
                continue;
            }
        }
        report.failure = Some(failure.clone());
        let Some(repairer) = o.repairer else { return Ok(report) };
        if repairs >= o.attempts {
            return Ok(report);
        }
        (o.log)(&format!("• Repairing {} …", where_(failure.step)));
        let proposal = match repairer.repair(plan, &author_failure(&failure)) {
            Ok(r) => r,
            Err(e) => {
                o.cancel.check()?;
                let message = e.to_string();
                report.repair_error = Some(message.clone());
                (o.log)(&format!("  ✗ Repair failed: {}", first_line(&message)));
                return Ok(report);
            }
        };
        let (after, fix) = match (failure.step, proposal) {
            (step, Repair::Setup(actions)) if step < 0 => (json(&actions)?, Fix::Setup(actions)),
            // `step` is a valid Step index here: the failure came from filming it.
            (step, Repair::Step(s)) if step >= 0 => (json(&s)?, Fix::Step(step as usize, s)),
            _ => {
                report.repair_error = Some(format!("The Repairer's answer does not fit {}", where_(failure.step)));
                (o.log)(&format!("  ✗ {}", report.repair_error.as_deref().unwrap_or_default()));
                return Ok(report);
            }
        };
        let before = match usize::try_from(failure.step) {
            Ok(i) => json(&plan.steps[i])?,
            Err(_) => json(&plan.setup.clone().unwrap_or_default())?,
        };
        let mut record = RepairRecord { step: failure.step, before, after, accepted: false };
        let decision = RepairDecision { step: failure.step, repair: record.clone(), failure: failure.clone() };
        if let (Some(progress), Some(_)) = (o.on_progress, o.decide) {
            progress(&RecordProgress {
                setup: if failure.step < 0 { SetupState::Failed } else { SetupState::Passed },
                steps: run.states.clone(),
                proposal: Some(decision.clone()),
            });
        }
        let accepted = o.decide.is_none_or(|decide| decide(&decision));
        record.accepted = accepted;
        report.repairs.push(record.clone());
        if let Some(on_repair) = o.on_repair {
            on_repair(&record);
        }
        if !accepted {
            (o.log)("  ✗ Repair rejected");
            return Ok(report);
        }
        match fix {
            Fix::Setup(actions) => plan.setup = Some(actions),
            Fix::Step(i, s) => {
                plan.steps[i] = s;
                todo.insert(i); // its Take, if any, no longer shows the Step
            }
        }
        report.failure = None;
        repairs += 1;
    }
}

/// The accepted replacement, applied to the Plan after its decision.
enum Fix {
    Setup(Vec<Action>),
    Step(usize, Step),
}

/// One browser session: replay up to the last Step in `todo`, film those Steps, store their Takes.
/// Removes the filmed Steps from `todo`.
fn film_run(plan: &mut Plan, todo: &mut BTreeSet<usize>, o: &RecordOptions) -> Result<RunResult> {
    let last = todo.iter().next_back().copied();
    let mut states: Vec<TakeRunState> = (0..plan.steps.len())
        .map(|i| {
            if todo.contains(&i) || last.is_some_and(|l| i < l) { TakeRunState::Pending } else { TakeRunState::Idle }
        })
        .collect();
    let mut setup = SetupState::Pending;
    // Narration first: a voice failure stops the run, it is never a Step failure.
    let mut clips: BTreeMap<usize, Clip> = BTreeMap::new();
    for &i in todo.iter() {
        o.cancel.check()?;
        clips.insert(i, (o.narrate)(i, &plan.steps[i])?);
    }
    emit(o, setup, &states);

    let session;
    let screen: Box<dyn Screen + '_> = match plan.platform() {
        Platform::Web => {
            session = open_session(o.browser, (o.session)())?;
            let page = &session.page;
            page.install_overlay()?;
            let found = Rc::new(RefCell::new(None));
            let hook = found.clone();
            let mut options = ActorOptions::new(session.viewport, o.base_url);
            options.cancel = o.cancel.clone();
            options.on_target = Some(Box::new(move |_: &Action, field: ErrorField, target: &Target| -> Result<()> {
                let fp = capture_fingerprint(target)?;
                *hook.borrow_mut() = Some((field, fp));
                Ok(())
            }));
            let frame = (
                (f64::from(session.viewport.width) * session.dpr).round() as u32,
                (f64::from(session.viewport.height) * session.dpr).round() as u32,
            );
            Box::new(WebScreen { page, actor: Actor::new(page, options), found, frame, sc: None })
        }
        Platform::Android => {
            let open = o.open_app.ok_or_else(|| err!("Android Plans are filmed from the CLI for now: diff2demo render --plan <file>, with \"app\" set in diff2demo.config.json"))?;
            Box::new(AppScreen { driver: open()? })
        }
        Platform::Ios => return Err(err!("iOS apps cannot be filmed yet (ADR 0013): Android and web are supported")),
    };
    let mut film = Film { screen, cancel: o.cancel.clone(), at: (-1, 0), fixes: vec![], filmed: vec![] };
    match film.play(plan, todo, &mut states, &mut setup, &clips, o) {
        Ok(()) => Ok(RunResult { failure: None, retake: None, states, filmed: film.filmed, fixes: film.fixes }),
        Err(Stop::Halt(e)) => Err(e),
        Err(stop) => {
            // A Step that failed as the cancel landed is a cancel, not a Step failure.
            o.cancel.check()?;
            let (step, action) = film.at;
            let retake = matches!(stop, Stop::Retake);
            let error = match stop {
                Stop::Fail(e) => e.to_string(),
                _ => String::new(),
            };
            let failure = Failure {
                step,
                action,
                error: first_line(&error),
                // The URL is for the report only: a page that cannot say where it is still gets its failure reported.
                url: film.screen.location(),
                observation: if retake {
                    String::new()
                } else {
                    film.screen.observe(action_at(plan, step, action).and_then(|a| a.selector()))
                },
            };
            if step < 0 {
                setup = SetupState::Failed;
            } else if let Ok(s) = usize::try_from(step) {
                states[s] = TakeRunState::Failed;
                for state in states.iter_mut().skip(s + 1) {
                    if *state != TakeRunState::Idle {
                        *state = TakeRunState::NotReached;
                    }
                }
            }
            emit(o, setup, &states);
            if retake {
                (o.log)(&format!("  ↻ filming {} again", where_(step)));
                return Ok(RunResult { failure: Some(failure), retake: Some(step), states, filmed: film.filmed, fixes: film.fixes });
            }
            (o.log)(&format!("    ✗ {}, action {}: {}", where_(step), action + 1, failure.error));
            Ok(RunResult { failure: Some(failure), retake: None, states, filmed: film.filmed, fixes: film.fixes })
        }
    }
}

/// One session's screen (a browser page or an app) and what it has done so far.
struct Film<'p> {
    screen: Box<dyn Screen + 'p>,
    cancel: Cancel,
    /// Where the run is: Step index (-1 for Setup) and Action index. A failure is reported here.
    at: (i64, usize),
    fixes: Vec<String>,
    filmed: Vec<usize>,
}

impl Film<'_> {
    /// Performs the Setup and the Steps up to the last one wanted, filming the wanted ones.
    fn play(
        &mut self,
        plan: &mut Plan,
        todo: &mut BTreeSet<usize>,
        states: &mut [TakeRunState],
        setup: &mut SetupState,
        clips: &BTreeMap<usize, Clip>,
        o: &RecordOptions,
    ) -> std::result::Result<(), Stop> {
        self.screen.perform(&Action::Goto { path: plan.start_path.clone() }).map_err(action_fail)?;
        *setup = SetupState::Running;
        emit(o, *setup, states);
        for j in 0..plan.setup.as_ref().map_or(0, Vec::len) {
            self.attempt(plan, -1, j, o)?;
        }
        *setup = SetupState::Passed;
        emit(o, *setup, states);

        let Some(last) = todo.iter().next_back().copied() else { return Ok(()) };
        for i in 0..=last {
            self.cancel.check().map_err(Stop::Halt)?;
            if !todo.contains(&i) {
                states[i] = TakeRunState::Replaying;
                emit(o, *setup, states);
                for j in 0..plan.steps[i].actions.len() {
                    self.attempt(plan, i as i64, j, o)?;
                }
                states[i] = TakeRunState::Replayed;
                emit(o, *setup, states);
                continue;
            }
            let names: Vec<&str> = plan.steps[i].actions.iter().map(Action::name).collect();
            let what = if names.is_empty() { "narration only".to_string() } else { names.join(", ") };
            (o.log)(&format!("  [{}/{}] filming {what}", i + 1, plan.steps.len()));
            let Some(clip) = clips.get(&i) else {
                return Err(Stop::Halt(err!("No Narration clip for Step {}", i + 1)));
            };
            states[i] = TakeRunState::Filming;
            emit(o, *setup, states);
            let take = self.film_take(plan, i, clip, o)?;
            todo.remove(&i);
            self.filmed.push(i);
            states[i] = TakeRunState::Filmed;
            emit(o, *setup, states);
            if let Some(on_take) = o.on_take {
                on_take(plan, i, &take);
            }
        }
        Ok(())
    }

    /// Performs Action `j` of Step `i` (-1 for Setup), applying its result to the Plan.
    fn attempt(&mut self, plan: &mut Plan, i: i64, j: usize, o: &RecordOptions) -> std::result::Result<(), Stop> {
        self.at = (i, j);
        let mut a = action_at(plan, i, j).cloned().ok_or_else(|| {
            Stop::Fail(Error::new(format!("{} has no Action {}", where_(i), j + 1)))
        })?;
        let outcome = self.run_action(&mut a, o);
        // Written back even when the Action failed: a fixed selector stays fixed for the Repair and the next run.
        if let Some(slot) = action_slot(plan, i, j) {
            *slot = a;
        }
        outcome
    }

    /// Performs one Action. A target missing from its selector is looked for by its Fingerprint at once, and
    /// the fixed selector is used: when filming, the Step is filmed again (`Stop::Retake`).
    fn run_action(&mut self, a: &mut Action, o: &RecordOptions) -> std::result::Result<(), Stop> {
        if self.cancel.is_cancelled() {
            return Err(Stop::Halt(cancelled()));
        }
        let e = match self.perform(a) {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        if self.cancel.is_cancelled() || e.kind == ErrorKind::Cancelled {
            return Err(Stop::Halt(cancelled()));
        }
        let field = match (e.kind, e.field) {
            (ErrorKind::NotFound, Some(f @ (ErrorField::Selector | ErrorField::To))) => f,
            _ => return Err(action_fail(e)),
        };
        let Some(old) = e.selector.clone() else { return Err(action_fail(e)) };
        let found = match fingerprint_of(a, field) {
            Some(fp) => self.screen.find_by_fingerprint(&old, &fp).map_err(Stop::Fail)?,
            None => None,
        };
        let found = match found {
            Some(f) if f != old => f,
            _ => return Err(action_fail(e)),
        };
        set_target(a, field, found.clone());
        let fix = format!("{}, action {}: {old} → {found} (matched by Fingerprint)", where_(self.at.0), self.at.1 + 1);
        self.fixes.push(fix.clone());
        (o.log)(&format!("    ~ {fix}"));
        if self.screen.paced() {
            return Err(Stop::Retake);
        }
        // Not filming: the Action is simply performed again with the fixed selector.
        self.perform(a).map_err(action_fail)
    }

    /// Performs `a` and applies the Fingerprint the Actor captured for its target, if any.
    fn perform(&mut self, a: &mut Action) -> std::result::Result<(), ActionError> {
        let result = self.screen.perform(a);
        if let Some((field, fp)) = self.screen.take_found() {
            set_fingerprint(a, field, fp);
        }
        result
    }

    /// Films Step `i` from where the page is now; stores and returns its Take. Errors (other than `Halt`) fail the
    /// Step, and no Take is stored.
    fn film_take(&mut self, plan: &mut Plan, i: usize, clip: &Clip, o: &RecordOptions) -> std::result::Result<Take, Stop> {
        let id = format!("step-{:02}-{}", i + 1, base36(u128::from(now_millis())));
        fs::create_dir_all(o.dir).map_err(|e| Stop::Halt(Error::new(format!("{}: {e}", o.dir.display()))))?;
        self.screen.caption(&plan.steps[i].narration);
        self.screen.start_take(o.dir, &id).map_err(Stop::Halt)?;
        let timed = self.film_timed(plan, i, clip, o);
        self.screen.end_take();
        let (start, end) = match timed {
            Ok(times) => times,
            Err(e) => {
                // The Take is already failing; its error is the one reported.
                self.screen.discard_take();
                return Err(e);
            }
        };
        let file = format!("{id}.mp4");
        self.screen.save_take(&o.dir.join(&file), o.ffmpeg.path(), o.out_width).map_err(Stop::Halt)?;

        // Guide screenshot, unfilmed: the Step's end state with its last target ringed. A shot that cannot be
        // taken is left out of the Take, not a failed Take.
        let shot = format!("{id}.png");
        let png = self.screen.shot(&self.cancel).map_err(Stop::Halt)?;
        let shot_ok = png.is_some_and(|png| fs::write(o.dir.join(&shot), png).is_ok());

        let probe = probe_video(o.ffmpeg, &o.dir.join(&file)).map_err(Stop::Halt)?;
        let take = Take {
            index: i,
            file: file.clone(),
            shot: shot_ok.then(|| shot.clone()),
            length: probe.duration,
            start,
            end,
            narration: clip.duration,
            step: step_digest(&plan.steps[i]),
            before: before_digest(plan, i),
            at: now_iso(),
        };
        let mut set = load_takes(o.dir).map_err(Stop::Halt)?;
        let old = take_statuses(plan, &set, &[]).into_iter().nth(i).and_then(|s| s.take);
        let (replaced, kept): (Vec<Take>, Vec<Take>) = set.takes.into_iter().partition(|t| old.as_ref() == Some(t));
        set.takes = kept;
        set.takes.push(take.clone());
        save_takes(o.dir, &set).map_err(Stop::Halt)?;
        for t in &replaced {
            remove_take_files(o.dir, t).map_err(Stop::Halt)?;
        }
        Ok(take)
    }

    /// The timed part of a Take: lead-in, the Actions, then the breath after the Narration (and the tail on the last
    /// Step). Returns the Take's start and end on the video's clock.
    fn film_timed(
        &mut self,
        plan: &mut Plan,
        i: usize,
        clip: &Clip,
        o: &RecordOptions,
    ) -> std::result::Result<(f64, f64), Stop> {
        sleep_secs(LEAD_IN, &self.cancel).map_err(Stop::Halt)?;
        let start = self.screen.take_now();
        self.screen.set_narration_ends(now_millis() + (clip.duration.max(0.0) * 1000.0) as u64);
        for j in 0..plan.steps[i].actions.len() {
            self.attempt(plan, i as i64, j, o)?;
        }
        let remaining = clip.duration + BREATH - (self.screen.take_now() - start);
        if remaining > 0.0 {
            sleep_secs(remaining, &self.cancel).map_err(Stop::Halt)?;
        }
        let end = self.screen.take_now();
        if i + 1 == plan.steps.len() {
            self.screen.caption("");
            sleep_secs(TAIL, &self.cancel).map_err(Stop::Halt)?;
        }
        Ok((start, end))
    }
}

/// Reports progress when a callback is set.
fn emit(o: &RecordOptions, setup: SetupState, states: &[TakeRunState]) {
    if let Some(on_progress) = o.on_progress {
        on_progress(&RecordProgress { setup, steps: states.to_vec(), proposal: None });
    }
}

/// The Action at Step `i` (-1 for Setup), index `j`.
fn action_at(plan: &Plan, i: i64, j: usize) -> Option<&Action> {
    match usize::try_from(i) {
        Err(_) => plan.setup.as_ref()?.get(j),
        Ok(s) => plan.steps.get(s)?.actions.get(j),
    }
}

fn action_slot(plan: &mut Plan, i: i64, j: usize) -> Option<&mut Action> {
    match usize::try_from(i) {
        Err(_) => plan.setup.as_mut()?.get_mut(j),
        Ok(s) => plan.steps.get_mut(s)?.actions.get_mut(j),
    }
}

/// The Fingerprint field of an Action that targets a selector (`'selector' in a` in the TS).
fn fingerprint_mut(a: &mut Action) -> Option<&mut Option<Fingerprint>> {
    match a {
        Action::Click { fingerprint, .. }
        | Action::Hover { fingerprint, .. }
        | Action::Highlight { fingerprint, .. }
        | Action::Fill { fingerprint, .. }
        | Action::Select { fingerprint, .. }
        | Action::Drag { fingerprint, .. }
        | Action::Press { selector: Some(_), fingerprint, .. }
        | Action::Scroll { selector: Some(_), fingerprint, .. } => Some(fingerprint),
        _ => None,
    }
}

/// The Fingerprint of the target that failed: a drag's `to` has its own.
fn fingerprint_of(a: &mut Action, field: ErrorField) -> Option<Fingerprint> {
    match (field, a) {
        (ErrorField::To, Action::Drag { to_fingerprint, .. }) => to_fingerprint.clone(),
        (ErrorField::To, _) => None,
        (_, a) => fingerprint_mut(a).and_then(|f| f.clone()),
    }
}

/// Stores a Fingerprint on the target it was captured for (TS `setFingerprint`).
fn set_fingerprint(a: &mut Action, field: ErrorField, fp: Fingerprint) {
    match (field, a) {
        (ErrorField::To, Action::Drag { to_fingerprint, .. }) => *to_fingerprint = Some(fp),
        (_, a) => {
            if let Some(slot) = fingerprint_mut(a) {
                *slot = Some(fp);
            }
        }
    }
}

/// Points the failing target at the element its Fingerprint found.
fn set_target(a: &mut Action, field: ErrorField, found: String) {
    match (field, a) {
        (ErrorField::To, Action::Drag { to, .. }) => *to = found,
        (_, Action::Press { selector, .. } | Action::Scroll { selector, .. }) => {
            if selector.is_some() {
                *selector = Some(found);
            }
        }
        (_, Action::Click { selector, .. }
        | Action::Hover { selector, .. }
        | Action::Highlight { selector, .. }
        | Action::Fill { selector, .. }
        | Action::Select { selector, .. }
        | Action::Drag { selector, .. }) => *selector = found,
        _ => {}
    }
}

fn author_failure(f: &Failure) -> author::Failure {
    author::Failure {
        step: f.step,
        action: f.action,
        error: f.error.clone(),
        url: f.url.clone(),
        observation: f.observation.clone(),
    }
}

fn action_fail(e: ActionError) -> Stop {
    if e.kind == ErrorKind::Cancelled { Stop::Halt(cancelled()) } else { Stop::Fail(e.into()) }
}

fn cancelled() -> Error {
    Error::new("Cancelled")
}

/// Sleeps `secs`, waking at once when the run is cancelled (which is an error).
pub(crate) fn sleep_secs(secs: f64, cancel: &Cancel) -> Result<()> {
    let end = Instant::now() + Duration::from_secs_f64(secs.max(0.0));
    loop {
        cancel.check()?;
        let now = Instant::now();
        if now >= end {
            return Ok(());
        }
        std::thread::sleep((end - now).min(Duration::from_millis(20)));
    }
}

fn json<T: Serialize>(v: &T) -> Result<Value> {
    to_value(v).map_err(|e| Error::new(e.to_string()))
}

/// `Step 3` or `Setup`, as the author reads it.
fn where_(i: i64) -> String {
    if i < 0 { "Setup".to_string() } else { format!("Step {}", i + 1) }
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or_default().to_string()
}

fn base36(mut n: u128) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".to_string();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}
