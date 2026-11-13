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
  userDir,
  validatePlan,
  type Plan,
  type ProjectConfig,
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
  RehearsalView,
} from '../shared/api.ts';
import { HttpError } from './http.ts';

const run = promisify(execFile);

export interface DemoMeta {
  id: DemoId;
  projectId: ProjectId;
  title: string;
  change?: { sha: string; subject: string };
  state: DemoState;
  updatedAt: string;
  error?: string;
  rehearsal?: RehearsalView;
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

export function shotFile(dir: string, i: number): string {
  return path.join(dir, 'shots', `step-${pad(i)}.png`);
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
      const meta = readMeta(dir);
      const recorded = existsSync(path.join(dir, 'recording', 'state.json'));
      const next: Partial<Record<DemoState, [DemoState, string?]>> = {
        planning: ['error', 'The Studio stopped while planning; plan the Change again'],
        rehearsing: ['draft'],
        'needs-repair-decision': ['draft'],
        rendering: [recorded ? 'rendered' : 'rehearsed'],
      };
      const to = next[meta.state];
      if (!to) continue;
      if (meta.rehearsal) delete meta.rehearsal.proposal;
      writeMeta(dir, meta);
      setState(dir, to[0], to[1]);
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

export function demoSummary(pid: ProjectId, dir: string, meta: DemoMeta): DemoSummary {
  const plan = readPlan(dir);
  const shot = shotFile(dir, 0);
  return {
    id: meta.id,
    projectId: pid,
    title: meta.title,
    change: meta.change,
    state: meta.state,
    updatedAt: meta.updatedAt,
    steps: plan?.steps.length ?? 0,
    thumbUrl: existsSync(shot) ? mediaUrl(shot) : undefined,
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

export async function projectDetail(repo: string): Promise<ProjectDetail> {
  return { ...projectSummary(repo), changes: await listChanges(repo) };
}

export async function listChanges(repo: string): Promise<ChangeInfo[]> {
  if (!existsSync(path.join(repo, '.git'))) return [];
  const { stdout } = await run(
    'git',
    ['-C', repo, 'log', '-n', '30', '--no-merges', '--numstat', '--format=%x1e%H%x1f%s%x1f%an%x1f%aI'],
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

/** Resolves a revision to a full commit sha and its subject; 400 when it is not a commit. */
export async function resolveCommit(repo: string, rev: string): Promise<{ sha: string; subject: string }> {
  if (!/^[0-9a-f]{4,40}$/i.test(rev)) throw new HttpError(400, '"sha" must be a commit id (4–40 hex characters)');
  let sha: string;
  try {
    const { stdout } = await run('git', ['-C', repo, 'rev-parse', '--verify', '--quiet', `${rev}^{commit}`]);
    sha = stdout.trim();
  } catch {
    throw new HttpError(400, `${rev} is not a commit in ${repo}`);
  }
  const { stdout } = await run('git', ['-C', repo, 'log', '-1', '--format=%s', sha]);
  return { sha, subject: stdout.trim() };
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

  const shots = plan.steps.map((_, i) => {
    const f = shotFile(dir, i);
    return existsSync(f) ? mediaUrl(f) : null;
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
    rehearsal: meta.rehearsal,
    media: { shots, clips },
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
const PLANNER_PROVIDERS: readonly string[] = ['anthropic', 'openai', 'claude-code'];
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
