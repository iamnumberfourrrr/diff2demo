// Change → Plan → Rehearsal (+ Repair) → Narration → Recording → Demo, Preview, Guide.
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import type { Plan } from './plan/types.ts';
import { validatePlan } from './plan/validate.ts';
import type { ProjectConfig } from './config.ts';
import { DEFAULTS } from './config.ts';
import { readChange } from './change.ts';
import { planDemo, plannerRepairer } from './author.ts';
import { createPlanner, defaultPlannerConfig } from './planner/index.ts';
import type { Planner } from './planner/types.ts';
import { createVoice, DEFAULT_VOICE } from './voice/index.ts';
import type { Clip } from './voice/types.ts';
import { rehearse } from './rehearse.ts';
import { renderReport } from './report.ts';
import { record } from './record.ts';
import { writeDemo, writeGuide, writePreview, writeSrt } from './outputs.ts';
import { startTargetApp } from './server.ts';
import { loadKeys } from './user.ts';

export interface ProduceOptions {
  repo: string;
  config: ProjectConfig;
  /** Demo file, `.mp4`; siblings share its base name. */
  out: string;
  /** Use this Plan (updated in place with Fingerprints and Repairs) instead of planning from a Change. */
  planFile?: string;
  /** git range of the Change, when planning. */
  range?: string;
  hint?: string;
  stopAfter?: 'plan' | 'rehearse';
  log: (line: string) => void;
}

export interface ProduceResult {
  passed: boolean;
  planFile: string;
  reportFile?: string;
  outputs: string[];
}

export class RehearsalFailed extends Error {}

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
    const change = readChange(o.repo, o.range ?? 'HEAD~1', c.uiPaths);
    const p = getPlanner();
    log(`• Planning from git diff ${change.range} (${change.files.length} files) with ${p.id} …`);
    plan = await planDemo({ planner: p, repo: o.repo, change, baseUrl: c.url, hint: o.hint, stages: c.stages, log });
    planFile = base + '.plan.json';
    savePlan(planFile, plan);
    log(`  Plan saved → ${displayPath(planFile)} ("${plan.title}", ${plan.steps.length} Steps)`);
  }
  if (o.stopAfter === 'plan') return { passed: true, planFile, outputs: [] };

  const app = await startTargetApp(c.url, c.start, o.repo, log);
  const work = mkdtempSync(path.join(os.tmpdir(), 'diff2demo-'));
  try {
    const browser = c.browser ?? DEFAULTS.browser;
    const session = { viewport: c.viewport ?? DEFAULTS.viewport, authProfile: c.authProfile };
    let repairer;
    try {
      repairer = plannerRepairer(getPlanner(), o.repo, c.url, log);
    } catch (e) {
      log(`  (no planner, so no Repair: ${(e as Error).message.split('\n')[0]})`);
    }
    const shotsDir = path.join(work, 'shots');
    const report = await rehearse(plan, {
      browser, session, baseUrl: c.url, log, shotsDir, repairer, attempts: c.repairAttempts ?? DEFAULTS.repairAttempts,
    });
    savePlan(planFile, plan);
    const reportFile = base + '.report.md';
    writeFileSync(reportFile, renderReport(plan, report));
    if (!report.passed) throw new RehearsalFailed(`Rehearsal failed; no Recording was made. See ${displayPath(reportFile)}`);
    const screenshots = report.rounds.at(-1)!.run.screenshots;
    if (o.stopAfter === 'rehearse') return { passed: true, planFile, reportFile, outputs: [] };

    const voiceCfg = c.voice ?? DEFAULT_VOICE;
    log(`• Narrating with ${voiceCfg.provider}${voiceCfg.voice ? ` (${voiceCfg.voice})` : ''} …`);
    const voice = createVoice(voiceCfg, keys);
    const clips: Clip[] = [];
    for (const [i, s] of plan.steps.entries()) clips.push(await voice.synthesize(s.narration, path.join(work, `narration-${String(i).padStart(2, '0')}`)));

    log(`• Recording ${c.url} (${browser.source}) …`);
    const rec = await record(plan, clips, { browser, session, baseUrl: c.url, workDir: work, outWidth: c.outWidth ?? DEFAULTS.outWidth, log });

    log('• Writing the Demo, captions, Preview and Guide …');
    const outputs = [o.out, base + '.srt', base + '.preview.gif', base + '.guide.md'];
    writeDemo(rec, clips, o.out, work);
    writeSrt(rec.timeline, outputs[1]);
    writePreview(rec, outputs[2]);
    writeGuide(plan, screenshots, outputs[3]);
    return { passed: true, planFile, reportFile, outputs };
  } finally {
    app.stop();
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
