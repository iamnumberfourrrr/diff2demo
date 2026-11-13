// What each queued job does: plan from a Change, Rehearse (with Repair decisions), Render, re-record one Step.
import { execFile } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { promisify } from 'node:util';
import {
  DEFAULTS, DEFAULT_VOICE, createPlanner, createVoice, defaultPlannerConfig, loadKeys, loadRecording, narrate,
  planDemo, plannerRepairer, readChange, record, rehearse, renderReport, rerecordBlocker, rerecordStep, saveRecording,
  startTargetApp, writeOutputs,
  type Clip, type Plan, type Planner, type ProjectConfig, type Recording, type RehearsalProgress, type Repairer,
  type TargetApp, type VoiceConfig, type VoiceProvider,
} from '@diff2demo/core';
import type { ClipInfo, DemoId, ProjectId, RehearsalView, StepStatus } from '../shared/api.ts';
import type { Bus, JobContext } from './jobs.ts';
import {
  demoDetail, demoDir, listDemos, mediaUrl, narrationCacheDir, now, pad, projectId, projectSummary, readMeta, readPlan,
  requireConfig, savePlan,
  setState, shotFile, writeJson, writeMeta,
} from './store.ts';

const run = promisify(execFile);
const EMPTY_TREE = '4b825dc642cb6eb9a060e54bf8d69288fbee4904';

export interface Env {
  bus: Bus;
  /** Running Target Apps by repo path, with the url/start they were started for. */
  apps: Map<string, { app: TargetApp; key: string }>;
  /** Pending Repair decisions by demo id. */
  decisions: Map<DemoId, (accept: boolean) => void>;
}

export function announce(env: Env, pid: ProjectId, repo: string, dir: string): void {
  env.bus.send({ type: 'demo', demo: demoDetail(pid, dir) });
  env.bus.send({ type: 'project', project: projectSummary(repo) });
}

/** Effective settings for a Demo: project config, defaults, and the Demo's own Auth Profile. */
export function effective(c: ProjectConfig, dir: string) {
  return {
    browser: c.browser ?? DEFAULTS.browser,
    session: { viewport: c.viewport ?? DEFAULTS.viewport, authProfile: readMeta(dir).authProfile ?? c.authProfile },
    outWidth: c.outWidth ?? DEFAULTS.outWidth,
    attempts: c.repairAttempts ?? DEFAULTS.repairAttempts,
    voice: c.voice ?? DEFAULT_VOICE,
  };
}

export function plannerFor(c: ProjectConfig): Planner {
  const keys = loadKeys();
  return createPlanner(c.planner ?? defaultPlannerConfig(keys), keys);
}

/** Starts (or reuses) the project's Target App; it keeps running until the Studio stops or its url/start change. */
export async function ensureApp(env: Env, repo: string, c: ProjectConfig, log: (l: string) => void): Promise<void> {
  const key = JSON.stringify([c.url, c.start ?? '']);
  const running = env.apps.get(repo);
  if (running?.key === key) return;
  if (running) {
    log('• The Target App settings changed; restarting it');
    running.app.stop();
    env.apps.delete(repo);
  }
  env.apps.set(repo, { app: await startTargetApp(c.url, c.start, repo, log), key });
}

/** The config on disk changed: every open view of this project and its Demos is refreshed from it. */
export function configChanged(env: Env, repo: string): void {
  env.bus.send({ type: 'project', project: projectSummary(repo) });
  const pid = projectId(repo);
  for (const d of listDemos(pid)) {
    try {
      env.bus.send({ type: 'demo', demo: demoDetail(pid, demoDir(pid, d.id)) });
    } catch {
      // an unreadable Demo is reported when it is opened
    }
  }
}

/** The parent..sha range of a commit; a root commit diffs against the empty tree. */
async function rangeOf(repo: string, sha: string): Promise<string> {
  try {
    await run('git', ['-C', repo, 'rev-parse', '--verify', '--quiet', `${sha}~1`]);
    return `${sha}~1..${sha}`;
  } catch {
    return `${EMPTY_TREE}..${sha}`;
  }
}

/** A job failure that already left the Demo in the right state. */
class KeptState extends Error {}

/** Runs `body`; any other failure marks the Demo 'error' with the message before the job fails. */
async function guarded(env: Env, pid: ProjectId, repo: string, dir: string, body: () => Promise<void>): Promise<void> {
  try {
    await body();
  } catch (e) {
    if (e instanceof KeptState) throw new Error(e.message);
    setState(dir, 'error', (e as Error).message.split('\n')[0]);
    announce(env, pid, repo, dir);
    throw e;
  }
}

export function planJob(env: Env, pid: ProjectId, repo: string, dir: string, sha: string, hint?: string) {
  return (ctx: JobContext) => guarded(env, pid, repo, dir, async () => {
    const c = requireConfig(repo);
    const change = readChange(repo, await rangeOf(repo, sha), c.uiPaths);
    const planner = plannerFor(c);
    ctx.log(`Planning from ${change.files.length} changed files with ${planner.id} …`);
    const plan = await planDemo({ planner, repo, change, baseUrl: c.url, hint, stages: c.stages, log: ctx.log });
    ctx.check();
    savePlan(dir, plan);
    const meta = readMeta(dir);
    meta.title = plan.title;
    writeMeta(dir, meta);
    setState(dir, 'draft');
    announce(env, pid, repo, dir);
  });
}

function emptyView(plan: Plan): RehearsalView {
  return { steps: plan.steps.map((): StepStatus => 'pending'), setup: 'pending', rounds: [], at: now() };
}

export function rehearseJob(env: Env, pid: ProjectId, repo: string, dir: string, did: DemoId) {
  return (ctx: JobContext) => guarded(env, pid, repo, dir, async () => {
    const c = requireConfig(repo);
    const plan = readPlan(dir);
    if (!plan?.steps.length) throw new Error('The Plan has no Steps to rehearse');
    const s = effective(c, dir);
    const meta = readMeta(dir);
    meta.state = 'rehearsing';
    meta.rehearsal = emptyView(plan);
    delete meta.error;
    writeMeta(dir, meta);
    rmSync(path.join(dir, 'shots'), { recursive: true, force: true });
    announce(env, pid, repo, dir);
    await ensureApp(env, repo, c, ctx.log);

    let repairer: Repairer | undefined;
    let plannerId = '';
    try {
      const planner = plannerFor(c);
      plannerId = planner.id;
      repairer = plannerRepairer(planner, repo, c.url, ctx.log);
    } catch (e) {
      ctx.log(`No planner, so no Repair: ${(e as Error).message.split('\n')[0]}`);
    }

    const repaired = new Set<number>();
    /** Index of the round published early while its Repair awaits a decision; onRound replaces it. */
    let provisional: number | undefined;
    const view = (): RehearsalView => readMeta(dir).rehearsal ?? emptyView(plan);
    const save = (v: RehearsalView) => {
      const m = readMeta(dir);
      m.rehearsal = { ...v, at: now() };
      writeMeta(dir, m);
      announce(env, pid, repo, dir);
    };
    const onProgress = (p: RehearsalProgress) => {
      const v = view();
      v.setup = p.setup === 'running' ? 'pending' : p.setup;
      v.steps = p.steps.map((st, i) => (st === 'passed' && repaired.has(i) ? 'repaired' : st));
      save(v);
      const done = p.steps.filter((st) => st === 'passed' || st === 'repaired').length;
      ctx.progress(done, plan.steps.length, `Round ${p.round + 1}`);
    };

    const report = await rehearse(plan, {
      browser: s.browser, session: s.session, baseUrl: c.url, log: ctx.log, shotsDir: path.join(dir, 'shots'),
      repairer, attempts: s.attempts, onProgress,
      onRound: (round) => {
        const v = view();
        const f = round.run.failure;
        const done = {
          steps: [...v.steps],
          setup: v.setup,
          failure: f && { step: f.step, action: f.action, error: f.error, url: f.url },
          fingerprintFixes: round.run.fingerprintFixes,
          repair: round.repair && { ...round.repair, accepted: round.accepted ?? false },
        };
        if (provisional === undefined) v.rounds.push(done);
        else v.rounds[provisional] = done;
        provisional = undefined;
        if (round.repair && round.accepted) repaired.add(round.repair.step);
        delete v.proposal;
        save(v);
      },
      decide: async (d) => {
        const v = view();
        v.proposal = { step: d.step, before: d.repair.before, after: d.repair.after, by: plannerId };
        // Publish the failed round now so the failure shows while the decision is pending.
        const f = d.failure;
        v.rounds.push({
          steps: [...v.steps], setup: v.setup,
          failure: { step: f.step, action: f.action, error: f.error, url: f.url },
          fingerprintFixes: [], repair: { ...d.repair, accepted: false },
        });
        provisional = v.rounds.length - 1;
        const m = readMeta(dir);
        m.state = 'needs-repair-decision';
        m.rehearsal = { ...v, at: now() };
        writeMeta(dir, m);
        announce(env, pid, repo, dir);
        ctx.waiting(true, 'Waiting for your Repair decision');
        const { promise, resolve } = Promise.withResolvers<boolean>();
        env.decisions.set(did, resolve);
        ctx.signal.addEventListener('abort', () => resolve(false), { once: true });
        const accept = await promise;
        env.decisions.delete(did);
        ctx.waiting(false, accept ? 'Repair accepted; rehearsing again' : 'Repair rejected');
        setState(dir, 'rehearsing');
        return accept;
      },
    });

    savePlan(dir, plan);
    writeFileSync(path.join(dir, 'report.md'), renderReport(plan, report));
    const v = view();
    v.passed = report.passed;
    delete v.proposal;
    const m = readMeta(dir);
    m.rehearsal = { ...v, at: now() };
    m.state = !report.passed ? 'rehearsal-failed' : loadRecording(path.join(dir, 'recording')) ? 'rendered' : 'rehearsed';
    writeMeta(dir, m);
    announce(env, pid, repo, dir);
  });
}

/** Synthesizes (or reuses) Step `i`'s Narration clip and records which text it was made from. */
export async function clipFor(dir: string, i: number, narration: string, voice: VoiceProvider, cfg: VoiceConfig): Promise<Clip> {
  mkdirSync(path.join(dir, 'clips'), { recursive: true });
  const clip = await narrate(voice, cfg, narration, path.join(dir, 'clips', `step-${pad(i)}`), narrationCacheDir());
  writeJson(path.join(dir, 'clips', `step-${pad(i)}.json`), { file: path.basename(clip.file), duration: clip.duration, narration });
  return clip;
}

export async function voiceClip(repo: string, dir: string, i: number): Promise<ClipInfo> {
  const c = requireConfig(repo);
  const plan = readPlan(dir);
  const step = plan?.steps[i];
  if (!step) throw new Error(`There is no Step ${i + 1}`);
  const cfg = c.voice ?? DEFAULT_VOICE;
  const clip = await clipFor(dir, i, step.narration, createVoice(cfg, loadKeys()), cfg);
  return { url: mediaUrl(clip.file), duration: clip.duration, narration: step.narration };
}

async function allClips(ctx: JobContext, dir: string, plan: Plan, cfg: VoiceConfig): Promise<Clip[]> {
  const voice = createVoice(cfg, loadKeys());
  const clips: Clip[] = [];
  for (const [i, s] of plan.steps.entries()) {
    ctx.check();
    ctx.progress(i, plan.steps.length, `Narrating Step ${i + 1}`);
    clips.push(await clipFor(dir, i, s.narration, voice, cfg));
  }
  return clips;
}

/** Writes the Demo, captions, Preview and Guide from the stored Recording; records them on the Demo. */
function writeAll(dir: string, plan: Plan, rec: Recording, clips: Clip[], work: string): void {
  const outDir = path.join(dir, 'out');
  rmSync(outDir, { recursive: true, force: true });
  mkdirSync(outDir, { recursive: true });
  const slug = plan.title.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'demo';
  const shots = plan.steps.map((_, i) => (existsSync(shotFile(dir, i)) ? shotFile(dir, i) : ''));
  const files = writeOutputs(plan, rec, clips, shots, path.join(outDir, `${slug}.mp4`), work);
  const m = readMeta(dir);
  m.outputs = files.map((f) => path.basename(f));
  m.timeline = rec.timeline.map(({ start, end, duration }) => ({ start, end, duration }));
  m.state = 'rendered';
  m.updatedAt = now();
  delete m.error;
  writeMeta(dir, m);
}

export function renderJob(env: Env, pid: ProjectId, repo: string, dir: string) {
  return (ctx: JobContext) => guarded(env, pid, repo, dir, async () => {
    const c = requireConfig(repo);
    const plan = readPlan(dir)!;
    const s = effective(c, dir);
    setState(dir, 'rendering');
    announce(env, pid, repo, dir);
    await ensureApp(env, repo, c, ctx.log);
    const clips = await allClips(ctx, dir, plan, s.voice);
    const work = mkdtempSync(path.join(os.tmpdir(), 'diff2demo-studio-'));
    try {
      ctx.progress(plan.steps.length, plan.steps.length + 1, 'Recording');
      const rec = await record(plan, clips, { browser: s.browser, session: s.session, baseUrl: c.url, workDir: work, outWidth: s.outWidth, log: ctx.log });
      ctx.check();
      const recDir = path.join(dir, 'recording');
      saveRecording(recDir, plan, rec);
      ctx.progress(plan.steps.length + 1, plan.steps.length + 1, 'Writing outputs');
      writeAll(dir, plan, { videoPath: path.join(recDir, 'recording.mp4'), timeline: rec.timeline }, clips, work);
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
    announce(env, pid, repo, dir);
  });
}

/** Why Step `i` cannot be re-recorded now, or undefined. */
export function rerecordProblem(dir: string, i: number): string | undefined {
  const stored = loadRecording(path.join(dir, 'recording'));
  if (!stored) return 'There is no Recording yet; render the Demo first';
  const plan = readPlan(dir);
  if (!plan) return 'The Demo has no Plan';
  return rerecordBlocker(stored, plan, i);
}

export function rerecordJob(env: Env, pid: ProjectId, repo: string, dir: string, i: number) {
  return (ctx: JobContext) => guarded(env, pid, repo, dir, async () => {
    const c = requireConfig(repo);
    const plan = readPlan(dir)!;
    const recDir = path.join(dir, 'recording');
    const stored = loadRecording(recDir);
    if (!stored) throw new Error('There is no Recording yet; render the Demo first');
    const s = effective(c, dir);
    const prior = readMeta(dir).state;
    setState(dir, 'rendering');
    announce(env, pid, repo, dir);
    const work = mkdtempSync(path.join(os.tmpdir(), 'diff2demo-studio-'));
    try {
      await ensureApp(env, repo, c, ctx.log);
      const clips = await allClips(ctx, dir, plan, s.voice);
      ctx.progress(plan.steps.length, plan.steps.length + 1, `Re-recording Step ${i + 1}`);
      let rec: Recording;
      try {
        rec = await rerecordStep(plan, clips, i, stored, {
          browser: s.browser, session: s.session, baseUrl: c.url, outWidth: s.outWidth, workDir: work, shotFile: shotFile(dir, i),
        });
      } catch (e) {
        // Nothing changed: the stored Recording and outputs stay as they were.
        setState(dir, prior);
        announce(env, pid, repo, dir);
        throw new KeptState((e as Error).message);
      }
      saveRecording(recDir, plan, rec);
      writeAll(dir, plan, { videoPath: path.join(recDir, 'recording.mp4'), timeline: rec.timeline }, clips, work);
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
    announce(env, pid, repo, dir);
  });
}
