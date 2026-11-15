// What each queued job does: plan from a Change or a Brief, record Steps into Takes (with Repair decisions), Render the Demo.
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  DEFAULTS, DEFAULT_VOICE, createPlanner, createVoice, defaultPlannerConfig, joinTakes, loadKeys, narrate,
  planDemo, plannerRepairer, pruneTakes, readChange, readUncommitted, recordTakes, renderReport, snapshotPage, startTargetApp, takeShots, writeOutputs,
  type Clip, type Plan, type Planner, type ProjectConfig, type Recording, type Repairer,
  type TargetApp, type VoiceConfig, type VoiceProvider,
} from '@diff2demo/core';
import type { ClipInfo, DemoId, ProjectId, RecordRunView } from '../shared/api.ts';
import { Cancelled, type Bus, type JobContext } from './jobs.ts';
import {
  demoDetail, demoDir, listDemos, mediaUrl, narrationCacheDir, now, pad, projectId, projectSummary, readMeta, readPlan,
  requireConfig, savePlan, setState, takesDir, takesOf, takesSignature, writeJson, writeMeta,
} from './store.ts';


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

/** What a Demo is planned from: commits, the work not yet committed, or a Brief and the app as it is now. */
export type PlanSource = { shas: string[] } | { uncommitted: true } | { brief: string };

export function planJob(env: Env, pid: ProjectId, repo: string, dir: string, source: PlanSource, hint?: string) {
  return (ctx: JobContext) => guarded(env, pid, repo, dir, async () => {
    const c = requireConfig(repo);
    const planner = plannerFor(c);
    let plan: Plan;
    if ('brief' in source) {
      // No code to read: the planner sees the start page as the viewer will.
      await ensureApp(env, repo, c, ctx.log);
      ctx.check();
      const e = effective(c, dir);
      ctx.log(`Reading ${c.url} …`);
      const page = await snapshotPage(e.browser, e.session, c.url);
      ctx.check();
      ctx.log(`Planning from the Brief with ${planner.id} …`);
      plan = await planDemo({ planner, repo, brief: source.brief, page, baseUrl: c.url, hint, stages: c.stages, log: ctx.log });
    } else {
      const change = 'shas' in source ? readChange(repo, source.shas, c.uiPaths) : readUncommitted(repo, c.uiPaths);
      ctx.log(`Planning from ${change.files.length} changed files${'shas' in source ? '' : ' (uncommitted)'} with ${planner.id} …`);
      plan = await planDemo({ planner, repo, change, baseUrl: c.url, hint, stages: c.stages, log: ctx.log });
    }
    ctx.check();
    savePlan(dir, plan);
    const meta = readMeta(dir);
    meta.title = plan.title;
    writeMeta(dir, meta);
    setState(dir, 'draft');
    announce(env, pid, repo, dir);
  });
}

function newRun(plan: Plan, targets: number[]): RecordRunView {
  const last = Math.max(...targets);
  return {
    targets,
    steps: plan.steps.map((_, i) => (targets.includes(i) || i < last ? 'pending' : 'idle')),
    setup: 'pending', fingerprintFixes: [], repairs: [], at: now(),
  };
}

/** Films `steps` into Takes, replaying the Steps between them unfilmed; a failing Step waits for a Repair decision. */
export function recordJob(env: Env, pid: ProjectId, repo: string, dir: string, did: DemoId, steps: number[]) {
  return (ctx: JobContext) => guarded(env, pid, repo, dir, async () => {
    const c = requireConfig(repo);
    const plan = readPlan(dir);
    if (!plan?.steps.length) throw new Error('The Plan has no Steps to record');
    const s = effective(c, dir);
    const meta = readMeta(dir);
    meta.state = 'recording';
    meta.run = newRun(plan, steps);
    delete meta.error;
    writeMeta(dir, meta);
    announce(env, pid, repo, dir);

    const view = (): RecordRunView => readMeta(dir).run ?? newRun(plan, steps);
    const save = (v: RecordRunView) => {
      const m = readMeta(dir);
      m.run = { ...v, at: now() };
      writeMeta(dir, m);
      announce(env, pid, repo, dir);
    };
    try {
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
      const voice = createVoice(s.voice, loadKeys());
      let filmed = 0;
      ctx.log(`• Recording ${c.url} (${s.browser.source}): filming ${steps.length} Step${steps.length === 1 ? '' : 's'} …`);
      ctx.progress(0, steps.length, 'Narrating');
      const report = await recordTakes(plan, {
        browser: s.browser, session: s.session, baseUrl: c.url, outWidth: s.outWidth, log: ctx.log,
        dir: takesDir(dir), steps, attempts: s.attempts, repairer, check: () => ctx.check(), signal: ctx.signal,
        narrate: (i, step) => clipFor(dir, i, step.narration, voice, s.voice),
        onProgress: (p) => {
          const v = view();
          v.setup = p.setup === 'running' ? 'pending' : p.setup;
          v.steps = p.steps;
          save(v);
          const at = p.steps.findIndex((st) => st === 'filming' || st === 'replaying');
          ctx.progress(filmed, steps.length, at < 0 ? undefined : `${p.steps[at] === 'filming' ? 'Filming' : 'Replaying'} Step ${at + 1}`);
        },
        onTake: () => {
          filmed++;
          savePlan(dir, plan); // Fingerprints and fixes the Take was filmed with
          announce(env, pid, repo, dir);
        },
        onRepair: (r) => {
          const v = view();
          v.repairs.push(r);
          delete v.proposal;
          delete v.failure;
          save(v);
        },
        decide: async (d) => {
          const v = view();
          const f = d.failure;
          v.proposal = { step: d.step, before: d.repair.before, after: d.repair.after, by: plannerId };
          v.failure = { step: f.step, action: f.action, error: f.error, url: f.url };
          const m = readMeta(dir);
          m.state = 'needs-repair-decision';
          m.run = { ...v, at: now() };
          writeMeta(dir, m);
          announce(env, pid, repo, dir);
          ctx.waiting(true, 'Waiting for your Repair decision');
          const { promise, resolve } = Promise.withResolvers<boolean>();
          env.decisions.set(did, resolve);
          ctx.signal.addEventListener('abort', () => resolve(false), { once: true });
          const accept = await promise;
          env.decisions.delete(did);
          ctx.check(); // Cancel during the decision stops the run instead of rejecting the Repair
          ctx.waiting(false, accept ? 'Repair accepted; filming again' : 'Repair rejected');
          setState(dir, 'recording');
          return accept;
        },
      });

      savePlan(dir, plan);
      pruneTakes(takesDir(dir), plan);
      writeFileSync(path.join(dir, 'report.md'), renderReport(plan, report));
      const v = view();
      v.passed = report.passed;
      v.fingerprintFixes = report.fingerprintFixes;
      if (report.failure) v.failure = { step: report.failure.step, action: report.failure.action, error: report.failure.error, url: report.failure.url };
      else delete v.failure;
      delete v.proposal;
      const m = readMeta(dir);
      m.run = { ...v, at: now() };
      m.state = 'draft'; // what it is now follows from the Takes
      m.updatedAt = now();
      writeMeta(dir, m);
      announce(env, pid, repo, dir);
      if (!report.passed) {
        const f = report.failure;
        throw new KeptState(f ? `${f.step < 0 ? 'Setup' : `Step ${f.step + 1}`} could not be filmed: ${f.error}` : report.repairError ?? 'Filming stopped');
      }
    } catch (e) {
      if (!(e instanceof Cancelled)) throw e;
      const m = readMeta(dir);
      m.state = 'draft';
      if (m.run) delete m.run.proposal;
      writeMeta(dir, m);
      announce(env, pid, repo, dir);
      throw new KeptState('Cancelled');
    }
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

/** Writes the Demo, captions, Preview and Guide from the joined Takes; records them on the Demo. */
function writeAll(dir: string, plan: Plan, rec: Recording, clips: Clip[], work: string, signature: string): void {
  const outDir = path.join(dir, 'out');
  rmSync(outDir, { recursive: true, force: true });
  mkdirSync(outDir, { recursive: true });
  const slug = plan.title.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'demo';
  const files = writeOutputs(plan, rec, clips, takeShots(plan, takesDir(dir)), path.join(outDir, `${slug}.mp4`), work);
  const m = readMeta(dir);
  m.outputs = files.map((f) => path.basename(f));
  m.timeline = rec.timeline.map(({ start, end, duration }) => ({ start, end, duration }));
  m.rendered = signature;
  m.state = 'draft'; // follows from the Takes: 'rendered' while they stay as joined
  m.updatedAt = now();
  delete m.error;
  writeMeta(dir, m);
}

/** Joins every Step's Take with its Narration into the Demo. No browser: everything was filmed already. */
export function renderJob(env: Env, pid: ProjectId, repo: string, dir: string) {
  return (ctx: JobContext) => guarded(env, pid, repo, dir, async () => {
    const c = requireConfig(repo);
    const plan = readPlan(dir)!;
    const s = effective(c, dir);
    setState(dir, 'rendering');
    announce(env, pid, repo, dir);
    const clips = await allClips(ctx, dir, plan, s.voice);
    const signature = takesSignature(takesOf(dir, plan));
    const work = mkdtempSync(path.join(os.tmpdir(), 'diff2demo-studio-'));
    try {
      ctx.progress(plan.steps.length, plan.steps.length + 1, 'Joining the Takes');
      const rec = joinTakes(plan, takesDir(dir), clips, path.join(work, 'recording.mp4'));
      ctx.check();
      ctx.progress(plan.steps.length, plan.steps.length + 1, 'Writing outputs');
      writeAll(dir, plan, rec, clips, work, signature);
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
    announce(env, pid, repo, dir);
  });
}
