// The Studio's HTTP contract, shared by the server (packages/studio/server) and the UI (packages/studio/src).
// Types only: safe to import from Node (type stripping) and from Vite.
import type { Action, Box, Fingerprint, Plan, Step } from '../../core/src/plan/types.ts';

export type { Action, Box, Fingerprint, Plan, Step };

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
  planner?: { provider: 'anthropic' | 'openai' | 'claude-code'; model?: string; baseUrl?: string };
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

export type DemoState =
  | 'planning'               // plan job running
  | 'draft'                  // Plan exists; not rehearsed since the last edit
  | 'rehearsing'
  | 'needs-repair-decision'  // Rehearsal stopped on a failure; a Repair proposal awaits accept/reject
  | 'rehearsal-failed'       // failed and nothing more to try (or Repair rejected)
  | 'rehearsed'              // current Plan passed Rehearsal; Render allowed
  | 'rendering'
  | 'rendered'               // outputs exist for the current Plan
  | 'error';                 // a job failed for a reason other than Rehearsal (see DemoDetail.error)

export interface DemoSummary {
  id: DemoId;
  projectId: ProjectId;
  title: string;
  /** The Change it was planned from. */
  change?: { sha: string; subject: string };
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
  /** Most recent first, at most 30. Empty when not a git repo. */
  changes: ChangeInfo[];
}

export type StepStatus = 'pending' | 'running' | 'passed' | 'failed' | 'not-reached' | 'repaired';

export interface RepairProposal {
  /** Step index, or -1 for Setup. */
  step: number;
  before: Step | Action[];
  after: Step | Action[];
  /** Planner provider id, e.g. "claude-code". */
  by: string;
}

export interface RehearsalRoundView {
  steps: StepStatus[];
  setup: 'passed' | 'failed' | 'pending';
  failure?: { step: number; action: number; error: string; url: string };
  fingerprintFixes: string[];
  repair?: { step: number; before: Step | Action[]; after: Step | Action[]; accepted: boolean };
}

export interface RehearsalView {
  /** Live statuses of the current (or last) round. */
  steps: StepStatus[];
  setup: 'passed' | 'failed' | 'pending';
  rounds: RehearsalRoundView[];
  /** Present while state is 'needs-repair-decision'. */
  proposal?: RepairProposal;
  passed?: boolean;
  /** ISO 8601 of the last update. */
  at: string;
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
  rehearsal?: RehearsalView;
  media: {
    /** Per Step: Guide screenshot from the latest Rehearsal that reached it (1280×720 CSS px of `viewport`), else null. */
    shots: (string | null)[];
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

export type JobKind = 'plan' | 'rehearse' | 'render' | 'rerecord' | 'voice';

export interface Job {
  id: JobId;
  kind: JobKind;
  projectId: ProjectId;
  demoId: DemoId;
  /** Human label, e.g. "Render Task priorities" or "Re-record Step 5". */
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
 *   POST   /api/projects/:pid/demos {sha, hint?}      → DemoSummary            create + enqueue a plan job (range sha~1..sha)
 *
 *   GET    /api/demos/:did                            → DemoDetail
 *   PUT    /api/demos/:did/plan       Plan            → DemoDetail             validated (400 + details); edits reset state to 'draft'
 *   DELETE /api/demos/:did                            → {}
 *   POST   /api/demos/:did/rehearse                   → Job
 *   POST   /api/demos/:did/repair     {accept}        → DemoDetail             only in 'needs-repair-decision'
 *   POST   /api/demos/:did/voice/:step                → ClipInfo               synthesize that Step's current Narration (cached)
 *   POST   /api/demos/:did/render                     → Job                    requires 'rehearsed' (or 'rendered')
 *   PUT    /api/demos/:did/auth-profile {name|null}   → DemoDetail             record as this Auth Profile (null: the project's)
 *   POST   /api/demos/:did/steps/:i/rerecord          → Job                    requires 'rendered'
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
