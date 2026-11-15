// Change → Plan → Narration → Takes (one per Step, + Repair) → joined Recording → Demo, Preview, Guide.
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import type { Plan, Step } from './plan/types.ts';
import { validatePlan } from './plan/validate.ts';
import type { ProjectConfig } from './config.ts';
import { DEFAULTS } from './config.ts';
import { readChange, readUncommitted } from './change.ts';
import { snapshotPage } from './engine/snapshot.ts';
import { planDemo, plannerRepairer } from './author.ts';
import { createPlanner, defaultPlannerConfig } from './planner/index.ts';
import type { Planner } from './planner/types.ts';
import { createVoice, DEFAULT_VOICE } from './voice/index.ts';
import type { Clip } from './voice/types.ts';
import { joinTakes, loadTakes, pruneTakes, recordTakes, takeShots, takeStatuses } from './takes.ts';
import { renderReport } from './report.ts';
import { writeOutputs } from './outputs.ts';
import { startTargetApp } from './server.ts';
import { loadKeys } from './user.ts';

export interface ProduceOptions {
  repo: string;
  config: ProjectConfig;
  /** Demo file, `.mp4`; siblings share its base name, Takes live in `<base>.takes/`. */
  out: string;
  /** Use this Plan (updated in place with Fingerprints and Repairs) instead of planning from a Change. */
  planFile?: string;
  /** git range of the Change, when planning. */
  range?: string;
  /** Plan from the work not yet committed instead of a range. */
  uncommitted?: boolean;
  /** Plan from this Brief and the start page as it is now: no Change, no git needed. */
  brief?: string;
  hint?: string;
  stopAfter?: 'plan';
  /** Film these Steps (0-based) again even when their Takes are fresh. */
  retake?: number[];
  log: (line: string) => void;
}

export interface ProduceResult {
  passed: boolean;
  planFile: string;
  reportFile?: string;
  outputs: string[];
}

/** A Step could not be filmed: no Demo was written. */
export class RecordingFailed extends Error {}

export async function produce(o: ProduceOptions): Promise<ProduceResult> {
  const { config: c, log } = o;
  const base = o.out.replace(/\.mp4$/i, '');
  mkdirSync(path.dirname(base), { recursive: true });
  const keys = loadKeys();
  let planner: Planner | undefined;
  const getPlanner = () => (planner ??= createPlanner(c.planner ?? defaultPlannerConfig(keys), keys));

  let plan: Plan;
  let planFile: string;
  if (o.planFile) {
    planFile = path.resolve(o.planFile);
    plan = validatePlan(JSON.parse(readFileSync(planFile, 'utf8')));
    log(`• Plan ${displayPath(planFile)} ("${plan.title}", ${plan.steps.length} Steps)`);
  } else {
    const p = getPlanner();
    if (o.brief) {
      // No code change: the planner reads the start page as it is now.
      const app = await startTargetApp(c.url, c.start, o.repo, log);
      let page: string;
      try {
        page = await snapshotPage(c.browser ?? DEFAULTS.browser, { viewport: c.viewport ?? DEFAULTS.viewport, authProfile: c.authProfile }, c.url);
      } finally {
        app.stop();
      }
      log(`• Planning from the Brief with ${p.id} …`);
      plan = await planDemo({ planner: p, repo: o.repo, brief: o.brief, page, baseUrl: c.url, hint: o.hint, stages: c.stages, log });
    } else {
      const change = o.uncommitted ? readUncommitted(o.repo, c.uiPaths) : readChange(o.repo, o.range ?? 'HEAD~1', c.uiPaths);
      log(`• Planning from ${o.uncommitted ? 'uncommitted changes' : `git diff ${change.range}`} (${change.files.length} files) with ${p.id} …`);
      plan = await planDemo({ planner: p, repo: o.repo, change, baseUrl: c.url, hint: o.hint, stages: c.stages, log });
    }
    planFile = base + '.plan.json';
    savePlan(planFile, plan);
    log(`  Plan saved → ${displayPath(planFile)} ("${plan.title}", ${plan.steps.length} Steps)`);
  }
  if (o.stopAfter === 'plan') return { passed: true, planFile, outputs: [] };

  const takesDir = base + '.takes';
  const work = mkdtempSync(path.join(os.tmpdir(), 'diff2demo-'));
  const voiceCfg = c.voice ?? DEFAULT_VOICE;
  const voice = createVoice(voiceCfg, keys);
  const clips = new Map<string, Clip>();
  const narrate = async (step: Step): Promise<Clip> => {
    let clip = clips.get(step.narration);
    if (!clip) {
      clip = await voice.synthesize(step.narration, path.join(work, `narration-${clips.size}`));
      clips.set(step.narration, clip);
    }
    return clip;
  };
  let app: { stop(): void } | undefined;
  try {
    log(`• Narrating with ${voiceCfg.provider}${voiceCfg.voice ? ` (${voiceCfg.voice})` : ''} …`);
    for (const s of plan.steps) await narrate(s);
    const statuses = takeStatuses(plan, loadTakes(takesDir), plan.steps.map((s) => clips.get(s.narration)!.duration));
    const retake = new Set(o.retake ?? []);
    const steps = statuses.flatMap((s, i) => (s.state !== 'fresh' || retake.has(i) ? [i] : []));
    const reportFile = base + '.report.md';
    if (steps.length) {
      app = await startTargetApp(c.url, c.start, o.repo, log);
      const browser = c.browser ?? DEFAULTS.browser;
      let repairer;
      try {
        repairer = plannerRepairer(getPlanner(), o.repo, c.url, log);
      } catch (e) {
        log(`  (no planner, so no Repair: ${(e as Error).message.split('\n')[0]})`);
      }
      const kept = plan.steps.length - steps.length;
      log(`• Recording ${c.url} (${browser.source}): filming ${steps.length} Step${steps.length === 1 ? '' : 's'}${kept ? `, keeping ${kept} Take${kept === 1 ? '' : 's'}` : ''} …`);
      const report = await recordTakes(plan, {
        browser, session: { viewport: c.viewport ?? DEFAULTS.viewport, authProfile: c.authProfile }, baseUrl: c.url,
        outWidth: c.outWidth ?? DEFAULTS.outWidth, log, dir: takesDir, steps, narrate: (_, step) => narrate(step),
        repairer, attempts: c.repairAttempts ?? DEFAULTS.repairAttempts,
        onTake: () => savePlan(planFile, plan),
      });
      savePlan(planFile, plan);
      writeFileSync(reportFile, renderReport(plan, report));
      if (!report.passed) throw new RecordingFailed(`A Step could not be filmed; no Demo was written. See ${displayPath(reportFile)}`);
    } else {
      log('• Every Step already has a Take; joining them');
    }
    pruneTakes(takesDir, plan);

    log('• Writing the Demo, captions, Preview and Guide …');
    const stepClips: Clip[] = [];
    for (const s of plan.steps) stepClips.push(await narrate(s));
    const rec = joinTakes(plan, takesDir, stepClips, path.join(work, 'recording.mp4'));
    const outputs = writeOutputs(plan, rec, stepClips, takeShots(plan, takesDir), o.out, work);
    return { passed: true, planFile, reportFile: steps.length ? reportFile : undefined, outputs };
  } finally {
    app?.stop();
    rmSync(work, { recursive: true, force: true });
  }
}

function savePlan(file: string, plan: Plan): void {
  writeFileSync(file, JSON.stringify(plan, null, 2) + '\n');
}

/** Relative to the working directory when inside it, else absolute. */
export function displayPath(file: string): string {
  const rel = path.relative(process.cwd(), file);
  return rel && !rel.startsWith('..') ? rel : file;
}
