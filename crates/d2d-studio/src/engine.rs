//! The Engine seam: everything the Studio asks of `@diff2demo/core` that needs a browser, ffmpeg, a model, a child
//! process or the Change reader. The Studio (this crate) owns routes, the job queue, persistence and the Live Page
//! hub; an [`Engine`] does the work behind them.
//!
//! Conventions:
//! - Everything blocks. A call that can take long takes a [`Cancel`]; once it is cancelled the call returns
//!   `Err(Error("Cancelled"))` (see [`is_cancelled`]) as soon as it can. Progress goes to a [`Log`].
//! - `&self`, `Send + Sync`, object-safe: the Studio holds one `Arc<dyn Engine>` and calls it from job threads,
//!   request threads and the Live Page threads at once.
//! - Errors are one human-readable message ([`Error`]); the Studio shows them as they are (first line only where
//!   the TypeScript did).
//! - Callbacks handed to the engine (`RecordObserver`, frame and change subscriptions) may be invoked from any
//!   engine thread. They are quick and never call back into the engine, but the engine must not call them while
//!   holding a lock that its own `LivePage` methods take.
//!
//! The pure bits of `@diff2demo/core` that the Studio needs live in this crate instead: Take statuses and digests
//! ([`crate::takes`]), the Live Page hub, the Target App registry, and the `render_report` text
//! (`d2d_media::render_report`).

use std::path::{Path, PathBuf};

use d2d_api::body::StepNarration;
use d2d_api::{
    Action, LiveInput, LiveResult, LiveState, LiveTarget, PickVerb, Plan, SetupStatus, Step, StepOrActions,
    StepStatus,
};
use d2d_media::{Clip, Failure, RecordReport, Recording};
use d2d_types::config::{BrowserConfig, BrowserSource, PlannerConfig, ProjectConfig, Viewport, VoiceConfig};
use d2d_types::{Cancel, Error, Log, Result};

/// The error text of a cancelled call.
pub const CANCELLED: &str = "Cancelled";

pub fn cancelled() -> Error {
    Error::new(CANCELLED)
}

pub fn is_cancelled(e: &Error) -> bool {
    e.0 == CANCELLED
}

/// The browser session a Demo uses: the viewport and who is signed in (`session` of `effective()` in the TS).
#[derive(Clone, Debug, PartialEq)]
pub struct SessionSettings {
    pub viewport: Viewport,
    /// The Demo's own Auth Profile, else the project config's.
    pub auth_profile: Option<String>,
    /// Mobile web: the phone the page is shown as. Its viewport is `viewport`.
    pub device: Option<d2d_types::device::DevicePreset>,
}

/// What a Demo is planned from (`PlanSource` in `pipelines.ts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanSource {
    /// One commit or a group, oldest first, full shas (as returned by [`Engine::ordered_commits`]).
    Shas(Vec<String>),
    /// The work not yet committed under the project folder.
    Uncommitted,
    /// A Brief; the request carries the start page's snapshot.
    Brief(String),
}

/// `planDemo`: read the Change (or take the Brief and `page`), ask the planner, validate the Plan.
pub struct PlanRequest<'a> {
    pub repo: &'a Path,
    pub config: &'a ProjectConfig,
    pub source: &'a PlanSource,
    /// The author's direction, when given.
    pub hint: Option<&'a str>,
    /// Brief only: the accessibility snapshot of the start page ([`Engine::snapshot_page`]).
    pub page: Option<&'a str>,
}

pub struct Planned {
    pub plan: Plan,
    /// The planner's provider id (`claude-code`, `anthropic`, …), for the log line.
    pub planner: String,
}

/// `draftNarration`: one spoken line per requested Step.
pub struct NarrationRequest<'a> {
    pub repo: &'a Path,
    pub config: &'a ProjectConfig,
    pub plan: &'a Plan,
    /// Steps (0-based) to write a line for.
    pub steps: &'a [usize],
    /// Accessibility snapshot of the Demo's open Live Page, when one is open.
    pub snapshot: Option<&'a str>,
}

/// A Rewrite: change `plan` the way the author says.
pub struct RewriteRequest<'a> {
    pub repo: &'a Path,
    pub config: &'a ProjectConfig,
    pub plan: &'a Plan,
    pub say: &'a str,
}

pub struct Rewritten {
    pub plan: Plan,
    /// One line per difference, in the author's Step numbers.
    pub changes: Vec<String>,
}

/// A Plan read from a file (GLOSSARY: Import).
pub struct ImportedPlan {
    pub plan: Plan,
    /// What the file was read as, e.g. "Playwright test".
    pub source: String,
    /// What was left out, and why.
    pub notes: Vec<String>,
}

/// Teach in a browser window: where it opens and as whom.
pub struct TeachOptions<'a> {
    pub repo: &'a Path,
    pub config: &'a ProjectConfig,
    pub start_path: &'a str,
    /// Listen to the microphone too (a Talk-through).
    pub talk: bool,
}

/// What the author taught, as a Plan. Steps may have no Narration yet.
pub struct TaughtPlan {
    pub plan: Plan,
    /// What the author should know: how the Steps were cut, clicks left out, a typed password.
    pub notes: Vec<String>,
}

/// A browser window the author is showing the Demo in.
pub trait TeachWindow: Send + Sync {
    /// Actions taught so far, the Step the author is on (from 1), and whether they pressed Done or closed it.
    fn status(&self) -> (usize, usize, bool);
    /// Stops watching, closes the window and writes the Plan. With a Talk-through, what was said is transcribed
    /// first. Called once.
    fn finish(&self, title: &str) -> Result<TaughtPlan>;
    /// Closes the window and throws away what was taught.
    fn cancel(&self);
}

/// A Repair the author must accept or reject (`RepairDecision` in `takes.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct RepairDecision {
    /// Step index, or -1 for Setup.
    pub step: i32,
    pub before: StepOrActions,
    pub after: StepOrActions,
    /// What stopped the run (Setup has `step == -1`).
    pub failure: Failure,
}

/// A Repair that was decided (`onRepair`): accepted ones are already applied to the Plan.
pub type AppliedRepair = d2d_api::RunRepair;

/// `onProgress`: what the run is doing with Setup and each Step. `setup` is `Pending` while Setup is running.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordProgress {
    pub setup: SetupStatus,
    pub steps: Vec<StepStatus>,
}

/// The Studio's side of a recording run, called by [`Engine::record`].
pub trait RecordObserver: Sync {
    /// The Narration clip Step `i` is paced to. Called before filming it, and again after a Repair changed the
    /// Step. A voice failure ends the run: it is never a Step failure.
    fn narrate(&self, i: usize, step: &Step) -> Result<Clip>;
    fn progress(&self, p: &RecordProgress);
    /// A new Take was stored for Step `i` (the engine already wrote `takes.json` and the files). `plan` may carry
    /// new Fingerprints or fixes: the Studio saves it.
    fn taken(&self, i: usize, plan: &Plan);
    fn repaired(&self, r: &AppliedRepair);
    /// A Repair is proposed. Blocks until the author decides (`true` = apply it and film again). Returns `false`
    /// when the job is cancelled meanwhile; the engine then sees `cancel` set and stops.
    fn decide(&self, d: &RepairDecision) -> bool;
}

/// `recordTakes` options.
pub struct RecordRequest<'a> {
    pub repo: &'a Path,
    pub config: &'a ProjectConfig,
    pub browser: &'a BrowserConfig,
    pub session: &'a SessionSettings,
    /// Takes directory (`<demo>/takes`); the engine writes `takes.json` there in the format of [`crate::takes`].
    pub takes_dir: &'a Path,
    /// Steps to film (0-based, ascending). Steps before the last of them that are not filmed are replayed.
    pub steps: &'a [usize],
    pub out_width: u32,
    /// Most Repairs in this run.
    pub attempts: u32,
    /// Repair failing Steps through the planner (false when none is available).
    pub repair: bool,
}

/// `startTargetApp`'s handle. `stop` is idempotent.
pub trait TargetApp: Send + Sync {
    fn stop(&self);
}

/// An Auth Profile sign-in window (`LoginWindow` in `auth.ts`).
pub trait LoginWindow: Send + Sync {
    /// Blocks until the author closes the page (or `save` closed the browser).
    fn wait_closed(&self);
    /// Saves cookies and storage as the Auth Profile, closes the browser, returns the file. Repeat calls share one save.
    fn save(&self) -> Result<PathBuf>;
}

/// `LiveOptions`.
pub struct LiveOptions<'a> {
    pub browser: &'a BrowserConfig,
    pub session: &'a SessionSettings,
    pub base_url: &'a str,
    /// `Plan.startPath`: where the Live Page opens.
    pub start_path: &'a str,
}

/// Why a Live Page request was not performed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveError {
    /// `LiveBusy`: the page is frozen (filming), replaying or closed. The Studio answers 409.
    Busy,
    /// The page's own problem; the Studio answers 422 with the first line.
    Failed(String),
}

impl From<Error> for LiveError {
    fn from(e: Error) -> Self {
        LiveError::Failed(e.0)
    }
}

pub type LiveResultOr<T> = std::result::Result<T, LiveError>;

/// Dropping a subscription unsubscribes it.
pub struct Subscription(Option<Box<dyn FnOnce() + Send>>);

impl Subscription {
    pub fn new(unsubscribe: impl FnOnce() + Send + 'static) -> Self {
        Subscription(Some(Box::new(unsubscribe)))
    }
    pub fn none() -> Self {
        Subscription(None)
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f();
        }
    }
}

/// Options of [`LivePage::act`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActOptions {
    pub value: Option<String>,
    /// The drop target of a drag.
    pub to: Option<LiveTarget>,
}

/// An open Live Page (ADR 0009; `LivePage` in `live/page.ts`): the Target App in the engine's browser, streamed as
/// JPEG frames and driven by the author's forwarded input. It never writes the Plan: callers append the Actions
/// it returns. Requests are performed in the order they arrive.
pub trait LivePage: Send + Sync {
    fn viewport(&self) -> Viewport;
    fn source(&self) -> BrowserSource;
    fn state(&self) -> LiveState;
    fn teach(&self) -> bool;
    fn url(&self) -> String;
    /// JPEG frames of the page; the latest one is delivered at once, from the subscribing thread or another.
    fn on_frame(&self, cb: Box<dyn Fn(&[u8]) + Send + Sync>) -> Subscription;
    /// The URL, state or Teach changed, or the page closed by itself.
    fn on_change(&self, cb: Box<dyn Fn() + Send + Sync>) -> Subscription;
    /// Forwards the events in order. `Busy` while not live.
    fn input(&self, events: &[LiveInput]) -> LiveResultOr<LiveResult>;
    /// Answers the last `choose` the page reported (a native `<select>`).
    fn choose(&self, value: &str) -> LiveResultOr<LiveResult>;
    /// A path, an absolute URL, or `back` | `forward` | `reload`.
    fn navigate(&self, to: &str) -> LiveResultOr<LiveResult>;
    /// Turning Teach off flushes a pending Type into `taught`.
    fn set_teach(&self, on: bool) -> LiveResultOr<LiveResult>;
    /// What a Pick at (x, y) would choose; no selectors resolved (selector "" and no alternatives).
    fn hover(&self, x: f64, y: f64) -> LiveResultOr<Option<LiveTarget>>;
    fn pick(&self, x: f64, y: f64) -> LiveResultOr<LiveTarget>;
    /// The text the author selected on the page, "" when none.
    fn copy_text(&self) -> LiveResultOr<String>;
    /// Performs the verb unfilmed on `target`; returns the Action with its Fingerprint.
    fn act(&self, target: &LiveTarget, verb: PickVerb, o: &ActOptions) -> LiveResultOr<Action>;
    /// Replays startPath, Setup and every Action before Action `action` of Step `step` (-1 = Setup). The page is
    /// `Replaying` meanwhile and reports through `on_change`.
    fn replay(&self, plan: &Plan, step: i32, action: usize) -> LiveResultOr<()>;
    /// Accessibility snapshot, for Draft Narration.
    fn snapshot(&self) -> Result<String>;
    /// Saves the page's sign-in as that Auth Profile (launch/remote sources only).
    fn save_auth_profile(&self, name: &str) -> LiveResultOr<()>;
    /// `true`: stop streaming and refuse input (filming); `false`: resume. Idempotent.
    fn freeze(&self, on: bool) -> Result<()>;
    fn close(&self) -> Result<()>;
}

/// Everything the Studio needs from the engine crates. See each method for what the TypeScript did.
pub trait Engine: Send + Sync {
    // ---- the Change reader (git.ts → core's change.ts) ----

    /// `orderedCommits(repo, revs)`: the full shas of `revs` (hex prefixes of 4–40 characters), oldest first, as
    /// one Change. Errors when a rev is not a commit or they cannot form one Change; the Studio answers 400.
    fn ordered_commits(&self, repo: &Path, revs: &[String]) -> Result<Vec<String>>;

    /// `uncommittedFiles(repo)`: files modified, staged or new under the project folder, paths relative to it.
    /// Called only inside a git work tree.
    fn uncommitted_files(&self, repo: &Path) -> Result<Vec<d2d_api::ChangedFile>>;

    // ---- project (routes.ts) ----

    /// `detectProject(repo).config`: what `init` would write.
    fn detect_project(&self, repo: &Path) -> Result<ProjectConfig>;

    /// `defaultPlannerConfig(loadKeys())`, or `None` when no planner is available (no key, no `claude`).
    fn default_planner(&self) -> Option<PlannerConfig>;

    /// The provider id of the planner `config.planner` (else the default) names; `Err` when none is available
    /// (the message says which keys to set). `plannerFor(config).id`.
    fn planner_id(&self, config: &ProjectConfig) -> Result<String>;

    // ---- planning (pipelines.ts planJob, routes.ts narration) ----

    /// The start page as the viewer sees it (accessibility snapshot), for a Brief. `snapshotPage`.
    fn snapshot_page(&self, browser: &BrowserConfig, session: &SessionSettings, url: &str, cancel: &Cancel) -> Result<String>;

    /// `readChange`/`readUncommitted` + `planDemo`. Logs its own progress ("Planning from N changed files with
    /// <planner> …"). Errors become the Demo's error.
    fn plan(&self, req: &PlanRequest, log: &Log, cancel: &Cancel) -> Result<Planned>;

    /// `draftNarration`: one `{step, text}` per requested Step.
    fn draft_narration(&self, req: &NarrationRequest, cancel: &Cancel) -> Result<Vec<StepNarration>>;

    /// A Rewrite: the Plan changed the way the author says, validated; unchanged Actions keep their Fingerprints.
    fn rewrite(&self, req: &RewriteRequest, log: &Log, cancel: &Cancel) -> Result<Rewritten>;

    /// Import: the Plan in a Chrome Recorder export, a Playwright test or a Cypress test. No browser, no planner.
    fn import_plan(&self, name: &str, text: &str, base_url: &str) -> Result<ImportedPlan>;

    /// Teach in a browser window: opens a visible window (or a tab in the author's Chrome, with the attach source)
    /// at `start_path` and watches what the author does there.
    fn open_teach_window(&self, o: &TeachOptions) -> Result<std::sync::Arc<dyn TeachWindow>>;

    // ---- filming and rendering ----

    /// `recordTakes`: films `req.steps` into Takes in `req.takes_dir` (replaying the Steps between them unfilmed),
    /// Repairing a failing Step through `obs.decide`. Mutates `plan` (Fingerprints, fixes, accepted Repairs).
    /// Returns the account of the run; a failed run is `Ok` with `passed == false`. Honors `cancel` between
    /// Steps and mid-Step, returning `Err("Cancelled")`.
    fn record(
        &self,
        req: &RecordRequest,
        plan: &mut Plan,
        obs: &dyn RecordObserver,
        log: &Log,
        cancel: &Cancel,
    ) -> Result<RecordReport>;

    /// One Narration clip (`createVoice` + `narrate` of one line): synthesizes `text` to `base` (extension chosen
    /// by the provider) with identical requests cached in `cache_dir`.
    fn narrate_clip(&self, voice: &VoiceConfig, text: &str, base: &Path, cache_dir: &Path) -> Result<Clip>;

    /// `joinTakes`: joins the fresh Take of every Step, in order, into one Recording at `out`. Errors with "Record
    /// these Steps first: …" when one is not fresh (the Studio checks first; this is the safety net).
    fn join_takes(&self, plan: &Plan, takes_dir: &Path, clips: &[Clip], out: &Path) -> Result<Recording>;

    /// `writeOutputs`: Demo mp4, captions, Preview and Guide beside `out`; returns the written paths in that order.
    /// `shots` is one Guide screenshot per Step ([`crate::takes::take_shots`]).
    fn write_outputs(
        &self,
        plan: &Plan,
        rec: &Recording,
        clips: &[Clip],
        shots: &[Option<PathBuf>],
        out: &Path,
        work_dir: &Path,
    ) -> Result<Vec<PathBuf>>;

    // ---- the Target App and sign-in ----

    /// `startTargetApp`: reuses an app already answering at `url`, else runs `start` in `cwd` and waits for it.
    /// `Err` says why it never answered. The Studio keeps the handle until the url/start change, a git action moves
    /// the tree, or it closes.
    fn start_target_app(&self, url: &str, start: Option<&str>, cwd: &Path, log: &Log, cancel: &Cancel) -> Result<Box<dyn TargetApp>>;

    /// `openLogin`: a visible browser at `url` for the author to sign in as Auth Profile `name`. Returns once the
    /// page has loaded; an unreachable URL is an `Err` and leaves no browser behind.
    fn open_login(&self, name: &str, url: &str) -> Result<Box<dyn LoginWindow>>;

    // ---- the Live Page ----

    /// `openLivePage`: opens `start_path` of the Target App in the configured browser source and starts streaming.
    fn open_live_page(&self, o: &LiveOptions) -> Result<std::sync::Arc<dyn LivePage>>;
}
