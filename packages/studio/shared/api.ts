// The Studio's HTTP contract, shared by the server (packages/studio/server) and the UI (packages/studio/src).
// Types only: safe to import from Node (type stripping) and from Vite.
import type { Action, Box, ClickModifier, Fingerprint, Plan, Step, WaitCondition } from '../../core/src/plan/types.ts';
import type { LiveInput, LiveOption, LiveResult, LiveState, LiveTarget, PickVerb } from '../../core/src/live/types.ts';

export type {
  Action, Box, ClickModifier, Fingerprint, LiveInput, LiveOption, LiveResult, LiveState, LiveTarget, PickVerb, Plan, Step, WaitCondition,
};
export type ProjectId = string;
export type DemoId = string;
export type JobId = string;

/** Mirrors ProjectConfig in @diff2demo/core (config.ts); the server keeps them structurally identical. */
export interface ProjectConfigDTO {
  url: string;
  start?: string;
  uiPaths?: string[];
  stages?: Record<string, string>;
  viewport?: { width: number; height: number };
  browser?: { source: 'launch' | 'attach' | 'remote'; endpoint?: string; headed?: boolean };
  authProfile?: string;
  voice?: { provider: 'kokoro' | 'say' | 'openai' | 'elevenlabs'; voice?: string; model?: string; speed?: number };
  planner?: { provider: 'anthropic' | 'openai' | 'openrouter' | 'claude-code'; model?: string; baseUrl?: string };
  repairAttempts?: number;
  outWidth?: number;
}

export interface ChangeInfo {
  sha: string;
  subject: string;
  author: string;
  /** ISO 8601. */
  when: string;
  files: { path: string; added: number; removed: number }[];
}

export interface GitBranch {
  /** Local name ("main") or remote-tracking name ("origin/feature"). */
  name: string;
  remote: boolean;
  current: boolean;
}

export interface GitState {
  /** null when HEAD is detached. */
  branch: string | null;
  /** Short sha of HEAD. */
  head: string;
  /** Files with uncommitted changes (tracked or untracked). */
  dirty: number;
  /** The branch's upstream, e.g. "origin/main"; absent when it has none. */
  upstream?: string;
  ahead: number;
  behind: number;
  /** Local branches first, then remote-only ones (a remote branch with a local counterpart is not repeated). */
  branches: GitBranch[];
}

export type DemoState =
  | 'planning'               // plan job running
  | 'draft'                  // Plan exists; some Steps have no fresh Take yet
  | 'recording'              // a record job is filming Steps
  | 'needs-repair-decision'  // filming stopped on a failure; a Repair proposal awaits accept/reject
  | 'recorded'               // every Step has a fresh Take; Render allowed
  | 'rendering'
  | 'rendered'               // outputs were made from the current Takes
  | 'error';                 // a job failed (see DemoDetail.error)

export interface DemoSummary {
  id: DemoId;
  projectId: ProjectId;
  title: string;
  /**
   * The Change it was planned from: one commit or a group (oldest first), or the work not yet committed then
   * (`uncommitted`, no shas); `subject` names it.
   */
  change?: { shas: string[]; subject: string; uncommitted?: true };
  /** The Brief it was planned from, when there was no Change. */
  brief?: string;
  state: DemoState;
  /** ISO 8601. */
  updatedAt: string;
  steps: number;
  /** First Guide shot, for thumbnails. */
  thumbUrl?: string;
}

export interface ProjectSummary {
  id: ProjectId;
  name: string;
  /** Absolute path of the repository. */
  path: string;
  isGit: boolean;
  /** Contents of diff2demo.config.json, or null when the repo has none yet. */
  config: ProjectConfigDTO | null;
  configError?: string;
  demos: DemoSummary[];
}

export interface ProjectDetail extends ProjectSummary {
  /** Recent commits touching the project folder, most recent first (`?limit=`, default 30). Empty when not a git repo. */
  changes: ChangeInfo[];
  /** Files under the project folder not yet committed (modified, staged, new); empty when clean or not a git repo. */
  uncommitted: ChangeInfo['files'];
  /** null when not a git repo. */
  git: GitState | null;
}

/** What a recording run did with each Step: filmed it, replayed it unfilmed to get past it, or left it alone. */
export type StepStatus = 'idle' | 'pending' | 'replaying' | 'replayed' | 'filming' | 'filmed' | 'failed' | 'not-reached';

export interface RepairProposal {
  /** Step index, or -1 for Setup. */
  step: number;
  before: Step | Action[];
  after: Step | Action[];
  /** Planner provider id, e.g. "claude-code". */
  by: string;
}

/** The current (or last) recording run of a Demo. */
export interface RecordRunView {
  /** Steps this run films (0-based). */
  targets: number[];
  steps: StepStatus[];
  setup: 'pending' | 'passed' | 'failed';
  failure?: { step: number; action: number; error: string; url: string };
  fingerprintFixes: string[];
  repairs: { step: number; before: Step | Action[]; after: Step | Action[]; accepted: boolean }[];
  /** Present while state is 'needs-repair-decision'. */
  proposal?: RepairProposal;
  /** Set when the run ended. */
  passed?: boolean;
  /** ISO 8601 of the last update. */
  at: string;
}

/** One Step filmed on its own. */
export interface TakeView {
  /** The Take's video. */
  url: string;
  /** Seconds of video. */
  length: number;
  /** ISO 8601. */
  recordedAt: string;
  /** fresh: shows the Step as it is now; stale: the Step or its Narration changed since (film it again before Render). */
  status: 'fresh' | 'stale';
  reason?: string;
  /** Fresh, but Setup or an earlier Step's Actions changed since: it may not follow on smoothly. Render is allowed. */
  drifted?: boolean;
}

export interface ClipInfo {
  url: string;
  /** Seconds. */
  duration: number;
  /** The Narration text it was synthesized from (stale when it differs from the Plan). */
  narration: string;
}

export interface OutputFile {
  kind: 'demo' | 'captions' | 'preview' | 'guide' | 'report' | 'plan';
  name: string;
  url: string;
  bytes: number;
}

export interface DemoDetail extends DemoSummary {
  plan: Plan;
  run?: RecordRunView;
  media: {
    /** Per Step: Guide screenshot from its Take (1280×720 CSS px of `viewport`), else null. */
    shots: (string | null)[];
    /** Per Step: its latest Take, else null. */
    takes: (TakeView | null)[];
    /** Per Step: latest synthesized Narration clip, else null. */
    clips: (ClipInfo | null)[];
  };
  /** Per Step: placement in the rendered Demo, seconds. Present once rendered. */
  timeline?: { start: number; end: number; duration: number }[];
  outputs?: OutputFile[];
  /** Effective settings (config + defaults). */
  settings: {
    voice: NonNullable<ProjectConfigDTO['voice']>;
    planner: NonNullable<ProjectConfigDTO['planner']> | null;
    browser: NonNullable<ProjectConfigDTO['browser']>;
    /** The Demo's own Auth Profile when set, else the project config's. */
    authProfile?: string;
  };
  viewport: { width: number; height: number };
  /** False until the author confirms the Start Point; the workspace opens on it until then. */
  startPointSet: boolean;
  /** Last job error when state is 'error'. */
  error?: string;
}

export type JobKind = 'plan' | 'record' | 'render' | 'voice';

export interface Job {
  id: JobId;
  kind: JobKind;
  projectId: ProjectId;
  demoId: DemoId;
  /** Human label, e.g. "Render Task priorities" or "Record Step 5". */
  label: string;
  state: 'queued' | 'running' | 'waiting' | 'done' | 'failed' | 'cancelled';
  createdAt: string;
  startedAt?: string;
  finishedAt?: string;
  progress?: { done: number; total: number; message?: string };
  error?: string;
  /** Last ~200 log lines. */
  log: string[];
}

/** Server-sent events on GET /api/events (each `data:` line is one JSON ServerEvent). */
export type ServerEvent =
  | { type: 'job'; job: Job }
  | { type: 'demo'; demo: DemoDetail }
  | { type: 'project'; project: ProjectSummary }
  | { type: 'log'; jobId: JobId; line: string }
  | { type: 'live'; live: LivePageView };

/** One Demo's Live Page (ADR 0009). Sent on open and on every change of state or URL. */
export interface LivePageView {
  demoId: DemoId;
  state: LiveState;
  /** When state is 'error' (or a replay failed). */
  error?: string;
  url: string;
  /** CSS px of the page; input coordinates use them. */
  viewport: { width: number; height: number };
  /** multipart/x-mixed-replace JPEG stream of the page, for an <img src>. */
  streamUrl: string;
  teach: boolean;
  /** attach: the author's own Chrome tab, which cannot be saved as an Auth Profile. */
  source: 'launch' | 'attach' | 'remote';
}

/** An open Live Page as the Live Pages menu shows it: its view, who is watching, and when it closes on its own. */
export interface LiveInstance extends LivePageView {
  /** Studio tabs streaming it now. */
  viewers: number;
  /** ISO 8601: when it closes because nobody has watched it for 10 minutes; absent while someone watches. */
  closesAt?: string;
}

export interface AuthProfileInfo {
  name: string;
  /** ISO 8601 (file mtime). */
  savedAt: string;
  /** Origins with cookies or storage. */
  origins: string[];
}

export interface ApiError { error: string; details?: string[] }

/**
 * Routes (JSON bodies; errors are 4xx/5xx with ApiError):
 *
 *   GET    /api/projects                              → ProjectSummary[]
 *   POST   /api/projects            {path}            → ProjectSummary          register a repository
 *   GET    /api/projects/:pid                         → ProjectDetail
 *   DELETE /api/projects/:pid                         → {}                      unregister (files untouched)
 *   POST   /api/projects/:pid/detect                  → ProjectConfigDTO        what `init` would write (not written)
 *   PUT    /api/projects/:pid/config  ProjectConfigDTO → ProjectSummary         writes diff2demo.config.json
 *   POST   /api/projects/:pid/demos {shas, hint?}     → DemoSummary            create + enqueue a plan job from one or more commits (one Change)
 *   POST   /api/projects/:pid/demos {uncommitted: true, hint?} → DemoSummary  plan from the work not yet committed under the project folder (a repo with no commits works)
 *   POST   /api/projects/:pid/demos {brief}           → DemoSummary            plan from a Brief and the start page as it is now: no Change, no git needed
 *   POST   /api/projects/:pid/demos {title}           → DemoSummary            Blank Demo: no Change, no planner; an empty Plan, Start Point not set
 *   POST   /api/projects/:pid/git/switch {branch}     → ProjectDetail          local branch, or "origin/x" (creates a tracking branch); 409 while a job runs
 *   POST   /api/projects/:pid/git/fetch               → ProjectDetail          git fetch --prune; 409 while a job runs
 *   POST   /api/projects/:pid/git/pull                → ProjectDetail          git pull --ff-only; 409 while a job runs
 *
 *   GET    /api/demos/:did                            → DemoDetail
 *   PUT    /api/demos/:did/plan       Plan            → DemoDetail             validated as a draft (Steps and Narration may be empty; 400 + details)
 *   DELETE /api/demos/:did                            → {}
 *   POST   /api/demos/:did/record     {steps?}        → Job                    film these Steps (0-based) into Takes; default: every Step without a fresh Take; 409 when one has no Narration
 *   POST   /api/demos/:did/repair     {accept}        → DemoDetail             only in 'needs-repair-decision'
 *   POST   /api/demos/:did/voice/:step                → ClipInfo               synthesize that Step's current Narration (cached)
 *   POST   /api/demos/:did/render                     → Job                    joins the Takes into the Demo; requires 'recorded' (or 'rendered')
 *   PUT    /api/demos/:did/auth-profile {name|null}   → DemoDetail             record as this Auth Profile (null: the project's); closes the Live Page
 *   PUT    /api/demos/:did/start-point {authProfile: name|null} → DemoDetail   confirms the Start Point (startPath is edited in the Plan); closes the Live Page if the profile changed
 *   POST   /api/demos/:did/narration {plan, steps?}   → {narrations: {step, text}[]}   planner drafts one line per Step (default: every Step with empty Narration); the UI writes them into the Plan
 *
 *   Live Page (one per Demo; the UI applies every returned Action to its Plan draft: the server never writes the Plan):
 *   GET    /api/live                                  → LiveInstance[]          every open Live Page, with viewers and when an unwatched one closes
 *   POST   /api/live/:did                             → LivePageView           open (or return the open one); starts the Target App and goes to the Plan's startPath
 *   DELETE /api/live/:did                             → {}                      close
 *   GET    /api/live/:did/stream                      → multipart/x-mixed-replace JPEG frames; the page closes 10 min after its last viewer leaves
 *   POST   /api/live/:did/input       {events: LiveInput[]} → LiveResult       in order; 409 while frozen (filming) or replaying
 *   POST   /api/live/:did/choose      {value}         → LiveResult             answers the last `choose` (native <select>)
 *   POST   /api/live/:did/navigate    {to}            → LiveResult             path, URL, or "back" | "forward" | "reload"
 *   POST   /api/live/:did/teach       {on}            → LiveResult             turning Teach off flushes a pending Type into
 *   POST   /api/live/:did/hover       {x, y}          → LiveTarget | null      what a Pick there would choose (no selectors resolved: selector "" and no alternatives)
 *   POST   /api/live/:did/pick        {x, y}          → LiveTarget             remembered as the Live Page's target
 *   POST   /api/live/:did/copy                        → {text}                  the selected text (a field's or the page's), for the Studio to put on the clipboard
 *   POST   /api/live/:did/act         {verb, value?, to?: {x, y}} → {action: Action, url}   performs the verb on the remembered target; `to` picks the drop target of a drag
 *   POST   /api/live/:did/replay      {plan, step, action} → LivePageView      Replays startPath, Setup and every Action before that one (step -1 = Setup; action may be the Step's length)
 *   POST   /api/live/:did/auth-profile {name}         → DemoDetail             saves the Live Page's sign-in as that Auth Profile and selects it for the Demo (launch/remote only)
 *
 *   GET    /api/jobs                                  → Job[]                   queue: newest first
 *   POST   /api/jobs/:id/cancel                       → Job
 *   GET    /api/events                                → text/event-stream of ServerEvent
 *
 *   GET    /api/auth-profiles                         → AuthProfileInfo[]
 *   POST   /api/auth-profiles         {name, url}     → {loginId}              opens a visible browser on this machine to sign in
 *   POST   /api/auth-logins/:loginId/finish           → AuthProfileInfo        saves and closes that browser
 *
 *   GET    /media/…                                   → files (screenshots, clips, outputs); URLs come only from the API
 */
