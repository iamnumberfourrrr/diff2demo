// The Studio's HTTP contract, shared by the server (packages/studio/server) and the UI (packages/studio/src).
// Types only: safe to import from Node (type stripping) and from Vite.
import type { Action, Box, ClickModifier, Fingerprint, Plan, Step, WaitCondition } from '../../core/src/plan/types.ts';

export type { Action, Box, ClickModifier, Fingerprint, Plan, Step, WaitCondition };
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
  /** The Change it was planned from: one commit or a group (oldest first); `subject` names it. */
  change?: { shas: string[]; subject: string };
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
  /** Recent commits of HEAD, most recent first (`?limit=`, default 30). Empty when not a git repo. */
  changes: ChangeInfo[];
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
  | { type: 'log'; jobId: JobId; line: string };

export interface PickCandidate {
  /** In viewport CSS px. */
  box: Box;
  /** Best selector (unique at pick time). */
  selector: string;
  /** Other unique selectors, best first. */
  alternatives: string[];
  fingerprint: Fingerprint;
}

export interface PickerFrame {
  sessionId: string;
  /** Current screenshot of the live Target App (cache-busted URL). */
  imageUrl: string;
  viewport: { width: number; height: number };
  /** Step/action the picker serves and which selector field it sets. */
  step: number;
  action: number;
  field: 'selector' | 'to';
  candidate?: PickCandidate;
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
 *   POST   /api/projects/:pid/git/switch {branch}     → ProjectDetail          local branch, or "origin/x" (creates a tracking branch); 409 while a job runs
 *   POST   /api/projects/:pid/git/fetch               → ProjectDetail          git fetch --prune; 409 while a job runs
 *   POST   /api/projects/:pid/git/pull                → ProjectDetail          git pull --ff-only; 409 while a job runs
 *
 *   GET    /api/demos/:did                            → DemoDetail
 *   PUT    /api/demos/:did/plan       Plan            → DemoDetail             validated (400 + details)
 *   DELETE /api/demos/:did                            → {}
 *   POST   /api/demos/:did/record     {steps?}        → Job                    film these Steps (0-based) into Takes; default: every Step without a fresh Take
 *   POST   /api/demos/:did/repair     {accept}        → DemoDetail             only in 'needs-repair-decision'
 *   POST   /api/demos/:did/voice/:step                → ClipInfo               synthesize that Step's current Narration (cached)
 *   POST   /api/demos/:did/render                     → Job                    joins the Takes into the Demo; requires 'recorded' (or 'rendered')
 *   PUT    /api/demos/:did/auth-profile {name|null}   → DemoDetail             record as this Auth Profile (null: the project's)
 *
 *   POST   /api/demos/:did/picker {step, action, field?} → PickerFrame         drives the Target App (unfilmed) to the state just before that Action
 *   POST   /api/picker/:sid/pick      {x, y}          → PickerFrame            x/y in viewport CSS px; sets `candidate`
 *   POST   /api/picker/:sid/apply     {selector?}     → DemoDetail             writes selector (default candidate.selector) + Fingerprint into the Plan
 *   DELETE /api/picker/:sid                           → {}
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
