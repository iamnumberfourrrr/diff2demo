//! The Studio's HTTP contract, shared by the server and the wasm UI (port of `packages/studio/shared/api.ts`).
//!
//! JSON is byte-compatible with the TypeScript API: camelCase keys, the same tag names, optional fields omitted.
//! Fields the TS types declare `T | null` (not `?:`) always serialize, as `null`. Keep this crate wasm-safe:
//! only serde and `d2d-types` (whose plan/config types are reused, never redefined).
//!
//! Routes (JSON bodies; errors are 4xx/5xx with [`ApiError`]) are documented on the server; the request and
//! response bodies of each live in [`body`].

pub mod body;
pub mod live;

use serde::{Deserialize, Serialize};

pub use d2d_types::config::{BrowserConfig, PlannerConfig, ProjectConfig as ProjectConfigDTO, VoiceConfig};
pub use d2d_types::plan::{Action, ClickModifier, Fingerprint, Plan, Rect, Step, WaitCondition};
pub use live::{
    KeyPhase, LiveChoose, LiveInput, LiveOption, LiveResult, LiveState, LiveTarget, MouseButton, PickVerb, TargetKind,
};

pub type ProjectId = String;
pub type DemoId = String;
pub type JobId = String;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub added: u32,
    pub removed: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ChangeInfo {
    pub sha: String,
    pub subject: String,
    pub author: String,
    /// ISO 8601.
    pub when: String,
    pub files: Vec<ChangedFile>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GitBranch {
    /// Local name ("main") or remote-tracking name ("origin/feature").
    pub name: String,
    pub remote: bool,
    pub current: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GitState {
    /// `null` when HEAD is detached.
    pub branch: Option<String>,
    /// Short sha of HEAD.
    pub head: String,
    /// Files with uncommitted changes (tracked or untracked).
    pub dirty: u32,
    /// The branch's upstream, e.g. "origin/main"; absent when it has none.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Local branches first, then remote-only ones.
    pub branches: Vec<GitBranch>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DemoState {
    /// Plan job running.
    Planning,
    /// Plan exists; some Steps have no fresh Take yet.
    Draft,
    /// A record job is filming Steps.
    Recording,
    /// Filming stopped on a failure; a Repair proposal awaits accept/reject.
    NeedsRepairDecision,
    /// Every Step has a fresh Take; Render allowed.
    Recorded,
    Rendering,
    /// Outputs were made from the current Takes.
    Rendered,
    /// A job failed (see `DemoDetail.error`).
    Error,
}

/// The Change a Demo was planned from: one commit or a group (oldest first), or the work not yet committed then.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ChangeRef {
    pub shas: Vec<String>,
    pub subject: String,
    /// `true` for the uncommitted work (no shas); the TS type is the literal `true`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub uncommitted: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DemoSummary {
    pub id: DemoId,
    pub project_id: ProjectId,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub change: Option<ChangeRef>,
    /// The Brief it was planned from, when there was no Change.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub brief: Option<String>,
    /// How it was made when not planned: "Imported from tour.spec.ts", "Shown in a browser window".
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub made_from: Option<String>,
    pub state: DemoState,
    /// ISO 8601.
    pub updated_at: String,
    pub steps: u32,
    /// First Guide shot, for thumbnails.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub thumb_url: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: ProjectId,
    pub name: String,
    /// Absolute path of the repository.
    pub path: String,
    pub is_git: bool,
    /// Contents of diff2demo.config.json, or `null` when the repo has none yet.
    pub config: Option<ProjectConfigDTO>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub config_error: Option<String>,
    pub demos: Vec<DemoSummary>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectDetail {
    #[serde(flatten)]
    pub summary: ProjectSummary,
    /// Recent commits touching the project folder, most recent first.
    pub changes: Vec<ChangeInfo>,
    /// Files not yet committed under the project folder.
    pub uncommitted: Vec<ChangedFile>,
    /// `null` when not a git repo.
    pub git: Option<GitState>,
}

/// What a recording run did with each Step.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum StepStatus {
    Idle,
    Pending,
    Replaying,
    Replayed,
    Filming,
    Filmed,
    Failed,
    NotReached,
}

/// A Step, or a list of Actions (Setup): the TS type `Step | Action[]`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum StepOrActions {
    Step(Step),
    Actions(Vec<Action>),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RepairProposal {
    /// Step index, or -1 for Setup.
    pub step: i32,
    pub before: StepOrActions,
    pub after: StepOrActions,
    /// Planner provider id, e.g. "claude-code".
    pub by: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SetupStatus {
    Pending,
    Passed,
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RunFailure {
    pub step: i32,
    pub action: u32,
    pub error: String,
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RunRepair {
    pub step: i32,
    pub before: StepOrActions,
    pub after: StepOrActions,
    pub accepted: bool,
}

/// The current (or last) recording run of a Demo.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecordRunView {
    /// Steps this run films (0-based).
    pub targets: Vec<u32>,
    pub steps: Vec<StepStatus>,
    pub setup: SetupStatus,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub failure: Option<RunFailure>,
    pub fingerprint_fixes: Vec<String>,
    pub repairs: Vec<RunRepair>,
    /// Present while state is `needs-repair-decision`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub proposal: Option<RepairProposal>,
    /// Set when the run ended.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub passed: Option<bool>,
    /// ISO 8601 of the last update.
    pub at: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TakeStatus {
    /// Shows the Step as it is now.
    Fresh,
    /// The Step or its Narration changed since: film it again before Render.
    Stale,
}

/// One Step filmed on its own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TakeView {
    /// The Take's video.
    pub url: String,
    /// Seconds of video.
    pub length: f64,
    /// ISO 8601.
    pub recorded_at: String,
    pub status: TakeStatus,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub reason: Option<String>,
    /// Fresh, but Setup or an earlier Step's Actions changed since: it may not follow on smoothly.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub drifted: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ClipInfo {
    pub url: String,
    /// Seconds.
    pub duration: f64,
    /// The Narration text it was synthesized from (stale when it differs from the Plan).
    pub narration: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OutputKind {
    Demo,
    Captions,
    Preview,
    Guide,
    Report,
    Plan,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct OutputFile {
    pub kind: OutputKind,
    pub name: String,
    pub url: String,
    pub bytes: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DemoMedia {
    /// Per Step: Guide screenshot from its Take (1280×720 CSS px of `viewport`), else `null`.
    pub shots: Vec<Option<String>>,
    /// Per Step: its latest Take, else `null`.
    pub takes: Vec<Option<TakeView>>,
    /// Per Step: latest synthesized Narration clip, else `null`.
    pub clips: Vec<Option<ClipInfo>>,
}

/// A Step's placement in the rendered Demo, seconds.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct TimelineEntry {
    pub start: f64,
    pub end: f64,
    pub duration: f64,
}

/// Effective settings (config + defaults).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DemoSettings {
    pub voice: VoiceConfig,
    /// `null` when no planner is configured.
    pub planner: Option<PlannerConfig>,
    pub browser: BrowserConfig,
    /// The Demo's own Auth Profile when set, else the project config's.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub auth_profile: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportDTO {
    pub width: u32,
    pub height: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DemoDetail {
    #[serde(flatten)]
    pub summary: DemoSummary,
    pub plan: Plan,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub run: Option<RecordRunView>,
    pub media: DemoMedia,
    /// Present once rendered.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub timeline: Option<Vec<TimelineEntry>>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub outputs: Option<Vec<OutputFile>>,
    pub settings: DemoSettings,
    pub viewport: ViewportDTO,
    /// False until the author confirms the Start Point; the workspace opens on it until then.
    pub start_point_set: bool,
    /// Last job error when state is `error`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum JobKind {
    Plan,
    Record,
    Render,
    Voice,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Queued,
    Running,
    Waiting,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    /// Queued, running or waiting: the job still owns its Demo.
    pub fn is_active(self) -> bool {
        matches!(self, JobState::Queued | JobState::Running | JobState::Waiting)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobProgress {
    pub done: u32,
    pub total: u32,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub message: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: JobId,
    pub kind: JobKind,
    pub project_id: ProjectId,
    pub demo_id: DemoId,
    /// Human label, e.g. "Render Task priorities" or "Record Step 5".
    pub label: String,
    pub state: JobState,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub finished_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub progress: Option<JobProgress>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
    /// Last ~200 log lines.
    pub log: Vec<String>,
}

/// Server-sent events on `GET /api/events` (each `data:` line is one JSON `ServerEvent`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ServerEvent {
    Job { job: Job },
    Demo { demo: Box<DemoDetail> },
    Project { project: ProjectSummary },
    #[serde(rename_all = "camelCase")]
    Log { job_id: JobId, line: String },
    Live { live: LivePageView },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BrowserSourceDTO {
    Launch,
    Attach,
    Remote,
}

/// One Demo's Live Page (ADR 0009). Sent on open and on every change of state or URL.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LivePageView {
    pub demo_id: DemoId,
    pub state: LiveState,
    /// When state is `error` (or a replay failed).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
    pub url: String,
    /// CSS px of the page; input coordinates use them.
    pub viewport: ViewportDTO,
    /// multipart/x-mixed-replace JPEG stream of the page, for an `<img src>`.
    pub stream_url: String,
    pub teach: bool,
    /// attach: the author's own Chrome tab, which cannot be saved as an Auth Profile.
    pub source: BrowserSourceDTO,
}

/// An open Live Page as the Live Pages menu shows it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LiveInstance {
    #[serde(flatten)]
    pub view: LivePageView,
    /// Studio tabs streaming it now.
    pub viewers: u32,
    /// ISO 8601: when it closes because nobody has watched it for 10 minutes; absent while someone watches.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub closes_at: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuthProfileInfo {
    pub name: String,
    /// ISO 8601 (file mtime).
    pub saved_at: String,
    /// Origins with cookies or storage.
    pub origins: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ApiError {
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub details: Option<Vec<String>>,
}
