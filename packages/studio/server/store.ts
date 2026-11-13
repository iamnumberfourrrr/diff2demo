// Studio storage under <userDir()>/studio: project registry, per-demo directories, and the API DTO mapping.
import { execFile } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { promisify } from 'node:util';
import {
  DEFAULTS,
  DEFAULT_VOICE,
  defaultPlannerConfig,
  loadConfig,
  loadKeys,
  orderedCommits,
  userDir,
  validatePlan,
  loadTakes,
  takeStatuses,
  type Plan,
  type ProjectConfig,
  type TakeStatus,
} from '@diff2demo/core';
import type {
  ChangeInfo,
  DemoDetail,
  DemoId,
  DemoState,
  DemoSummary,
  OutputFile,
  ProjectConfigDTO,
  ProjectDetail,
  ProjectId,
  ProjectSummary,
  RecordRunView,
  TakeView,
} from '../shared/api.ts';
import { HttpError } from './http.ts';
import { gitState } from './git.ts';

const run = promisify(execFile);

export interface DemoMeta {
  id: DemoId;
  projectId: ProjectId;
  title: string;
  change?: { shas: string[]; subject: string };
  state: DemoState;
  updatedAt: string;
  error?: string;
  /** The current (or last) recording run. */
  run?: RecordRunView;
  /** Which Takes the outputs in out/ were made from (see `takesSignature`). */
  rendered?: string;
  timeline?: { start: number; end: number; duration: number }[];
  /** File names in out/ from the last render. */
  outputs?: string[];
  /** Auth Profile for this Demo, overriding the project config's. */
  authProfile?: string;
}

export function studioDir(): string {
  return path.join(userDir(), 'studio');
}

export function narrationCacheDir(): string {
  return path.join(studioDir(), 'cache', 'narration');
}

/** Mirrors the stored name to /media/<path under studioDir>. */
export function mediaUrl(file: string): string {
  const rel = path.relative(studioDir(), file).split(path.sep).map(encodeURIComponent).join('/');
  return `/media/${rel}`;
}

export function pad(i: number): string {
  return String(i + 1).padStart(2, '0');
}

export function takesDir(dir: string): string {
  return path.join(dir, 'takes');
}

/** Length of each Step's Narration clip, when one was made from its current text. */
export function clipLengths(dir: string, plan: Plan): (number | undefined)[] {
  return plan.steps.map((s, i) => {
    const info = path.join(dir, 'clips', `step-${pad(i)}.json`);
    if (!existsSync(info)) return undefined;
    const clip = readJsonFile(info) as { duration: number; narration: string };
    return clip.narration === s.narration ? clip.duration : undefined;
  });
}

export function takesOf(dir: string, plan: Plan): TakeStatus[] {
  return takeStatuses(plan, loadTakes(takesDir(dir)), clipLengths(dir, plan));
}

/** Identifies the set of Takes a render joins; empty unless every Step has a fresh Take. */
export function takesSignature(statuses: TakeStatus[]): string {
  return statuses.length && statuses.every((s) => s.state === 'fresh') ? statuses.map((s) => s.take!.file).join('|') : '';
}

/** Stored while a job works on the Demo; otherwise the state follows from its Takes and outputs. */
const JOB_STATES: Partial<Record<DemoState, true>> = { planning: true, recording: true, 'needs-repair-decision': true, rendering: true, error: true };

export function demoState(meta: DemoMeta, statuses: TakeStatus[]): DemoState {
  if (JOB_STATES[meta.state]) return meta.state;
  const sig = takesSignature(statuses);
  if (!sig) return 'draft';
  return meta.rendered === sig && meta.outputs?.length ? 'rendered' : 'recorded';
}

export function now(): string {
  return new Date().toISOString();
}

export function writeJson(file: string, value: unknown): void {
  mkdirSync(path.dirname(file), { recursive: true });
  const tmp = `${file}.tmp`;
  writeFileSync(tmp, `${JSON.stringify(value, null, 2)}\n`);
  renameSync(tmp, file);
}

function readJsonFile(file: string): unknown {
  return JSON.parse(readFileSync(file, 'utf8')) as unknown;
}

// ---- project registry ----

export function projectId(repo: string): ProjectId {
  return createHash('sha256').update(repo).digest('hex').slice(0, 12);
}

function registryFile(): string {
  return path.join(studioDir(), 'projects.json');
}

export function readRegistry(): string[] {
  const file = registryFile();
  if (!existsSync(file)) return [];
  const v = readJsonFile(file);
  return Array.isArray(v) ? v.filter((p): p is string => typeof p === 'string') : [];
}

export function writeRegistry(paths: string[]): void {
  writeJson(registryFile(), paths);
}

export function repoOf(pid: ProjectId): string {
  const repo = readRegistry().find((p) => projectId(p) === pid);
  if (!repo) throw new HttpError(404, `No project ${pid}`);
  return repo;
}

// ---- demos ----

function projectsDir(): string {
  return path.join(studioDir(), 'projects');
}

export function demosDir(pid: ProjectId): string {
  return path.join(projectsDir(), pid, 'demos');
}

export function demoDir(pid: ProjectId, did: DemoId): string {
  return path.join(demosDir(pid), did);
}

/** Locates a demo by id across projects (demo ids are random, so they are unique). */
export function findDemo(did: DemoId): { pid: ProjectId; dir: string } {
  if (!/^[0-9a-f]{12}$/.test(did)) throw new HttpError(404, `No demo ${did}`);
  if (existsSync(projectsDir())) {
    for (const pid of readdirSync(projectsDir())) {
      const dir = demoDir(pid, did);
      if (existsSync(path.join(dir, 'demo.json'))) return { pid, dir };
    }
  }
  throw new HttpError(404, `No demo ${did}`);
}

export function readMeta(dir: string): DemoMeta {
  return readJsonFile(path.join(dir, 'demo.json')) as DemoMeta;
}

export function writeMeta(dir: string, meta: DemoMeta): void {
  writeJson(path.join(dir, 'demo.json'), meta);
}

/** Updates the state (and error) and persists. */
export function setState(dir: string, state: DemoState, error?: string): DemoMeta {
  const meta = readMeta(dir);
  meta.state = state;
  meta.updatedAt = now();
  if (error === undefined) delete meta.error;
  else meta.error = error;
  writeMeta(dir, meta);
  return meta;
}

/**
 * Jobs and pending Repair decisions live in memory: after a restart, Demos left mid-job are settled
 * honestly. Returns how many were recovered.
 */
export function recoverInterrupted(): number {
  const root = path.join(studioDir(), 'projects');
  if (!existsSync(root)) return 0;
  let n = 0;
  for (const pid of readdirSync(root)) {
    const demos = demosDir(pid);
    if (!existsSync(demos)) continue;
    for (const did of readdirSync(demos)) {
      const dir = path.join(demos, did);
      if (!existsSync(path.join(dir, 'demo.json'))) continue;
      const meta = readMeta(dir) as DemoMeta & { rehearsal?: unknown };
      // Rehearsal and whole-Plan Recordings are gone (ADR 0008): their leftovers go once.
      const legacy = meta.rehearsal !== undefined || existsSync(path.join(dir, 'recording')) || existsSync(path.join(dir, 'shots'));
      if (legacy) {
        delete meta.rehearsal;
        rmSync(path.join(dir, 'recording'), { recursive: true, force: true });
        rmSync(path.join(dir, 'shots'), { recursive: true, force: true });
      }
      const interrupted = JOB_STATES[meta.state] && meta.state !== 'error';
      if (!legacy && !interrupted) continue;
      if (meta.run) delete meta.run.proposal;
      if (meta.state === 'planning') {
        meta.state = 'error';
        meta.error = 'The Studio stopped while planning; plan the Change again';
      } else if (interrupted || !JOB_STATES[meta.state]) {
        meta.state = 'draft';
      }
      writeMeta(dir, meta);
      n++;
    }
  }
  return n;
}

export function readPlan(dir: string): Plan | undefined {
  const file = path.join(dir, 'plan.json');
  return existsSync(file) ? validatePlan(readJsonFile(file)) : undefined;
}

export function savePlan(dir: string, plan: Plan): void {
  writeJson(path.join(dir, 'plan.json'), plan);
}

export function emptyPlan(title: string): Plan {
  return { version: 2, title, startPath: '/', steps: [] };
}

export function listDemos(pid: ProjectId): DemoSummary[] {
  const root = demosDir(pid);
  if (!existsSync(root)) return [];
  const out: DemoSummary[] = [];
  for (const did of readdirSync(root)) {
    const dir = path.join(root, did);
    if (!existsSync(path.join(dir, 'demo.json'))) continue;
    out.push(demoSummary(pid, dir, readMeta(dir)));
  }
  return out.sort((a, b) => (a.updatedAt < b.updatedAt ? 1 : -1));
}

/** Demos planned from one commit stored `{sha, subject}`; a Change is a list of commits, so those read as `{shas: [sha]}`. */
function changeOf(stored: DemoMeta['change'] | { sha: string; subject: string }): DemoSummary['change'] {
  if (!stored) return undefined;
  return 'shas' in stored ? stored : { shas: [stored.sha], subject: stored.subject };
}

export function demoSummary(pid: ProjectId, dir: string, meta: DemoMeta): DemoSummary {
  const plan = readPlan(dir);
  const takes = plan ? takesOf(dir, plan) : [];
  const shot = takes[0]?.take?.shot;
  return {
    id: meta.id,
    projectId: pid,
    title: meta.title,
    change: changeOf(meta.change),
    state: demoState(meta, takes),
    updatedAt: meta.updatedAt,
    steps: plan?.steps.length ?? 0,
    thumbUrl: shot ? mediaUrl(path.join(takesDir(dir), shot)) : undefined,
  };
}

// ---- config ----

export function readConfig(repo: string): { config: ProjectConfig | null; error?: string } {
  try {
    return { config: loadConfig(repo) ?? null };
  } catch (e) {
    return { config: null, error: e instanceof Error ? e.message : String(e) };
  }
}

/** The config a job needs; a missing or broken config is a 400 at the route. */
export function requireConfig(repo: string): ProjectConfig {
  const { config, error } = readConfig(repo);
  if (error) throw new HttpError(400, `Config error: ${error}`);
  if (!config) throw new HttpError(400, 'This project has no diff2demo.config.json yet; save its config first');
  return config;
}

// ---- projects ----

export function projectSummary(repo: string): ProjectSummary {
  const pid = projectId(repo);
  const { config, error } = readConfig(repo);
  return {
    id: pid,
    name: path.basename(repo),
    path: repo,
    isGit: existsSync(path.join(repo, '.git')),
    config,
    configError: error,
    demos: listDemos(pid),
  };
}

export async function projectDetail(repo: string, limit: number): Promise<ProjectDetail> {
  const summary = projectSummary(repo);
  return {
    ...summary,
    changes: await listChanges(repo, limit),
    git: summary.isGit ? await gitState(repo) : null,
  };
}

export async function listChanges(repo: string, limit: number): Promise<ChangeInfo[]> {
  if (!existsSync(path.join(repo, '.git'))) return [];
  const { stdout } = await run(
    'git',
    ['-C', repo, 'log', '-n', String(limit), '--no-merges', '--numstat', '--format=%x1e%H%x1f%s%x1f%an%x1f%aI'],
    { maxBuffer: 64 * 1024 * 1024 },
  );
  return stdout
    .split('\x1e')
    .slice(1)
    .map((chunk) => {
      const [head = '', ...rest] = chunk.split('\n');
      const [sha = '', subject = '', author = '', when = ''] = head.split('\x1f');
      const files = rest
        .filter((l) => l.trim())
        .map((l) => {
          const [a = '', r = '', ...p] = l.split('\t');
          return { path: p.join('\t'), added: Number(a) || 0, removed: Number(r) || 0 };
        });
      return { sha, subject, author, when, files };
    });
}

/** Full shas of a Change's commits (oldest first) and its name: the commit's subject, or "N commits: <newest subject>". 400 when one is not a commit. */
export async function resolveChange(repo: string, revs: string[]): Promise<{ shas: string[]; subject: string }> {
  for (const rev of revs) {
    if (!/^[0-9a-f]{4,40}$/i.test(rev)) throw new HttpError(400, '"shas" must be commit ids (4–40 hex characters)');
  }
  let shas: string[];
  try {
    shas = orderedCommits(repo, revs);
  } catch (e) {
    throw new HttpError(400, e instanceof Error ? e.message : String(e));
  }
  const { stdout } = await run('git', ['-C', repo, 'log', '-1', '--format=%s', shas[shas.length - 1]!]);
  const newest = stdout.trim();
  return { shas, subject: shas.length === 1 ? newest : `${shas.length} commits: ${newest}` };
}

// ---- demo detail ----

const OUTPUT_KINDS: [suffix: string, kind: OutputFile['kind']][] = [
  ['.preview.gif', 'preview'],
  ['.guide.md', 'guide'],
  ['.srt', 'captions'],
  ['.mp4', 'demo'],
];

function kindOf(name: string): OutputFile['kind'] {
  const hit = OUTPUT_KINDS.find(([suffix]) => name.endsWith(suffix));
  return hit ? hit[1] : 'demo';
}

function outputFile(file: string, kind: OutputFile['kind']): OutputFile | undefined {
  if (!existsSync(file)) return undefined;
  return { kind, name: path.basename(file), url: mediaUrl(file), bytes: statSync(file).size };
}

/** The planner a Demo would use, or null when none is available (no key, no `claude`). */
function plannerOrNull(): NonNullable<ProjectConfigDTO['planner']> | null {
  try {
    return defaultPlannerConfig(loadKeys());
  } catch {
    return null;
  }
}

export function demoDetail(pid: ProjectId, dir: string): DemoDetail {
  const meta = readMeta(dir);
  const repo = repoOf(pid);
  const { config } = readConfig(repo);
  const plan = readPlan(dir) ?? emptyPlan(meta.title);
  const summary = demoSummary(pid, dir, meta);

  const statuses = takesOf(dir, plan);
  const tdir = takesDir(dir);
  const shots = statuses.map((s) => (s.take?.shot ? mediaUrl(path.join(tdir, s.take.shot)) : null));
  const takes = statuses.map((s): TakeView | null => {
    if (!s.take || s.state === 'missing') return null;
    const view: TakeView = { url: mediaUrl(path.join(tdir, s.take.file)), length: s.take.length, recordedAt: s.take.at, status: s.state };
    if (s.reason) view.reason = s.reason;
    if (s.drifted) view.drifted = true;
    return view;
  });
  const clips = plan.steps.map((_, i) => {
    const info = path.join(dir, 'clips', `step-${pad(i)}.json`);
    if (!existsSync(info)) return null;
    const { file, duration, narration } = readJsonFile(info) as { file: string; duration: number; narration: string };
    return { url: mediaUrl(path.join(dir, 'clips', file)), duration, narration };
  });

  const renderedOutputs = (meta.outputs ?? []).flatMap((name) => {
    const f = outputFile(path.join(dir, 'out', name), kindOf(name));
    return f ? [f] : [];
  });
  const outputs = [
    ...renderedOutputs,
    ...[outputFile(path.join(dir, 'report.md'), 'report'), outputFile(path.join(dir, 'plan.json'), 'plan')].flatMap((f) =>
      f ? [f] : [],
    ),
  ];

  const detail: DemoDetail = {
    ...summary,
    plan,
    run: meta.run,
    media: { shots, takes, clips },
    settings: {
      voice: config?.voice ?? DEFAULT_VOICE,
      planner: config?.planner ?? plannerOrNull(),
      browser: config?.browser ?? DEFAULTS.browser,
      authProfile: meta.authProfile ?? config?.authProfile,
    },
    viewport: config?.viewport ?? DEFAULTS.viewport,
    error: meta.error,
  };
  if (meta.timeline) detail.timeline = meta.timeline;
  if (outputs.length) detail.outputs = outputs;
  return detail;
}

// ---- config DTO validation ----

const isStr = (x: unknown): x is string => typeof x === 'string';
const isStrs = (x: unknown): x is string[] => Array.isArray(x) && x.every(isStr);
const isStrMap = (x: unknown): x is Record<string, string> =>
  typeof x === 'object' && x !== null && Object.values(x).every(isStr);
const isNatural = (x: unknown): x is number => typeof x === 'number' && Number.isInteger(x) && x >= 0;
const isPositiveInt = (x: unknown): x is number => typeof x === 'number' && Number.isInteger(x) && x > 0;
const isDims = (x: unknown): x is { width: number; height: number } =>
  typeof x === 'object' && x !== null && 'width' in x && typeof x.width === 'number' && 'height' in x && typeof x.height === 'number';
const isBrowser = (x: unknown): x is NonNullable<ProjectConfigDTO['browser']> =>
  typeof x === 'object' && x !== null && 'source' in x && (x.source === 'launch' || x.source === 'attach' || x.source === 'remote');
const VOICE_PROVIDERS: readonly string[] = ['kokoro', 'say', 'openai', 'elevenlabs'];
const PLANNER_PROVIDERS: readonly string[] = ['anthropic', 'openai', 'openrouter', 'claude-code'];
const isVoice = (x: unknown): x is NonNullable<ProjectConfigDTO['voice']> =>
  typeof x === 'object' && x !== null && 'provider' in x && typeof x.provider === 'string' && VOICE_PROVIDERS.includes(x.provider);
const isPlanner = (x: unknown): x is NonNullable<ProjectConfigDTO['planner']> =>
  typeof x === 'object' && x !== null && 'provider' in x && typeof x.provider === 'string' && PLANNER_PROVIDERS.includes(x.provider);

const CONFIG_KEYS = [
  'url', 'start', 'uiPaths', 'stages', 'viewport', 'browser', 'authProfile', 'voice', 'planner', 'repairAttempts', 'outWidth',
];

/** Checks a PUT config body: known keys with the right shapes. Core's loadConfig re-validates on read. */
export function asProjectConfig(body: unknown): ProjectConfigDTO {
  if (typeof body !== 'object' || body === null || Array.isArray(body)) throw new HttpError(400, 'Expected a config object');
  for (const k of Object.keys(body)) {
    if (!CONFIG_KEYS.includes(k)) throw new HttpError(400, `Unknown config key "${k}"`);
  }
  const field = <T>(key: string, guard: (x: unknown) => x is T, what: string): T | undefined => {
    const x: unknown = Reflect.get(body, key);
    if (x === undefined) return undefined;
    if (!guard(x)) throw new HttpError(400, `"${key}" ${what}`);
    return x;
  };
  const url: unknown = Reflect.get(body, 'url');
  if (typeof url !== 'string' || !/^https?:\/\//.test(url)) throw new HttpError(400, '"url" must be an http(s) URL');
  return {
    url,
    start: field('start', isStr, 'must be a string'),
    authProfile: field('authProfile', isStr, 'must be a string'),
    uiPaths: field('uiPaths', isStrs, 'must be an array of strings'),
    stages: field('stages', isStrMap, 'must map names to strings'),
    viewport: field('viewport', isDims, 'must be {width, height}'),
    browser: field('browser', isBrowser, "must be {source: 'launch' | 'attach' | 'remote', …}"),
    voice: field('voice', isVoice, 'must be {provider, …}'),
    planner: field('planner', isPlanner, 'must be {provider, …}'),
    repairAttempts: field('repairAttempts', isNatural, 'must be a non-negative integer'),
    outWidth: field('outWidth', isPositiveInt, 'must be a positive integer'),
  };
}
