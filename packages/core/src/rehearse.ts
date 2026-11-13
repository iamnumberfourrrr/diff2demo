// Rehearsal: perform the whole Plan unfilmed and unnarrated, proving every Action works (ADR 0005).
// Failed targets are matched by Fingerprint first; what still fails goes to the planner for Repair.
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import type { Action, Fingerprint, Plan, Step } from './plan/types.ts';
import type { BrowserConfig, SessionOptions } from './engine/browser.ts';
import { openSession } from './engine/browser.ts';
import { Actor, ActionError } from './engine/actor.ts';
import type { TargetField } from './engine/actor.ts';
import { OVERLAY } from './engine/overlay.ts';
import { captureFingerprint, findByFingerprint, observe } from './engine/locate.ts';

export interface Failure {
  /** Step index, or -1 for Setup. */
  step: number;
  action: number;
  error: string;
  url: string;
  /** Accessibility tree of the page (or the frame the target is in) at the failure. */
  observation: string;
}

export interface RehearsalRun {
  passed: boolean;
  /** Steps that completed. */
  completed: number;
  failure?: Failure;
  /** Selectors rewritten from Fingerprints during this run. */
  fingerprintFixes: string[];
  /** One screenshot per Step (final passing run only), for the Guide. */
  screenshots: string[];
}

export type StepState = 'pending' | 'running' | 'passed' | 'failed' | 'not-reached' | 'repaired';

/** Live state of the current Rehearsal round, emitted on every change. */
export interface RehearsalProgress {
  round: number;
  setup: 'pending' | 'running' | 'passed' | 'failed';
  steps: StepState[];
  /** Present while a Repair waits for `decide`. */
  proposal?: RepairDecision;
}

export interface RehearseOptions {
  browser: BrowserConfig;
  session: SessionOptions;
  baseUrl: string;
  log: (line: string) => void;
  /** Where to write one screenshot per Step. */
  shotsDir?: string;
  /** Live per-Step state (-1 = Setup), before and after each Step is performed. */
  onStep?: (i: number, state: 'running' | 'passed' | 'failed') => void;
}

function setFingerprint(a: Action, field: TargetField, fp: Fingerprint): void {
  if (field === 'to' && a.action === 'drag') a.toFingerprint = fp;
  else if ('selector' in a) a.fingerprint = fp;
}

/** One Rehearsal. Mutates `plan`: records Fingerprints and applies Fingerprint fixes. */
export async function rehearseOnce(plan: Plan, o: RehearseOptions): Promise<RehearsalRun> {
  const session = await openSession(o.browser, o.session);
  const { page } = session;
  await page.addInitScript(OVERLAY);
  const actor = new Actor({
    page, viewport: session.viewport, baseUrl: o.baseUrl, paced: false,
    onTarget: async (a, field, loc, box) => setFingerprint(a, field, await captureFingerprint(loc, box)),
  });
  const run: RehearsalRun = { passed: false, completed: 0, fingerprintFixes: [], screenshots: [] };
  const where = (i: number) => (i < 0 ? 'Setup' : `Step ${i + 1}`);

  const attempt = async (i: number, j: number, a: Action) => {
    try {
      await actor.perform(a);
    } catch (e) {
      if (!(e instanceof ActionError) || e.kind !== 'not-found' || (e.field !== 'selector' && e.field !== 'to')) throw e;
      const fp = e.field === 'to' ? (a.action === 'drag' ? a.toFingerprint : undefined) : ('fingerprint' in a ? a.fingerprint : undefined);
      const old = e.selector!;
      const found = fp && (await findByFingerprint(page, old, fp));
      if (!found || found === old) throw e;
      if (e.field === 'to' && a.action === 'drag') a.to = found;
      else if ('selector' in a) a.selector = found;
      const fix = `${where(i)}, action ${j + 1}: ${old} → ${found} (matched by Fingerprint)`;
      run.fingerprintFixes.push(fix);
      o.log(`    ~ ${fix}`);
      await actor.perform(a);
    }
  };

  let at = { step: -1, action: 0 };
  try {
    await actor.perform({ action: 'goto', path: plan.startPath });
    o.onStep?.(-1, 'running');
    for (const [j, a] of (plan.setup ?? []).entries()) { at = { step: -1, action: j }; await attempt(-1, j, a); }
    o.onStep?.(-1, 'passed');
    if (o.shotsDir) mkdirSync(o.shotsDir, { recursive: true });
    for (const [i, step] of plan.steps.entries()) {
      o.onStep?.(i, 'running');
      actor.lastBox = null;
      for (const [j, a] of step.actions.entries()) { at = { step: i, action: j }; await attempt(i, j, a); }
      if (o.shotsDir) {
        const file = path.join(o.shotsDir, `step-${String(i + 1).padStart(2, '0')}.png`);
        await actor.ring(actor.lastBox);
        await page.waitForTimeout(400); // the ring animates in
        await page.screenshot({ path: file, scale: 'css' });
        await actor.ring(null);
        run.screenshots.push(file);
      }
      run.completed = i + 1;
      o.onStep?.(i, 'passed');
    }
    run.passed = true;
  } catch (e) {
    const err = e as Error;
    const failedAction = at.step < 0 ? plan.setup?.[at.action] : plan.steps[at.step]?.actions[at.action];
    run.failure = {
      ...at,
      error: err.message.split('\n')[0],
      url: page.url(),
      observation: await observe(page, failedAction && 'selector' in failedAction ? failedAction.selector : undefined),
    };
    o.log(`    ✗ ${where(at.step)}, action ${at.action + 1}: ${run.failure.error}`);
    o.onStep?.(at.step, 'failed');
  } finally {
    await session.close();
  }
  return run;
}

export interface Repairer {
  /** Returns a replacement for the failing Step (or Setup when failure.step is -1). */
  repair(plan: Plan, failure: Failure): Promise<Step | Action[]>;
}

export interface RepairRecord {
  step: number;
  before: Step | Action[];
  after: Step | Action[];
}

export interface Round {
  run: RehearsalRun;
  repair?: RepairRecord;
  /** Whether the proposed Repair was applied; absent when none was proposed. */
  accepted?: boolean;
  repairError?: string;
}

export interface RehearsalReport {
  passed: boolean;
  rounds: Round[];
}

export interface RepairDecision {
  step: number;
  repair: RepairRecord;
  failure: Failure;
}

export interface RehearseHooks {
  /** Live state, emitted on every change. */
  onProgress?: (p: RehearsalProgress) => void;
  /** Called when a Round ends, after any Repair decision. */
  onRound?: (round: Round) => void;
  /** Asked before a Repair is applied; false stops the Rehearsal as failed. Absent: auto-accept (CLI). */
  decide?: (decision: RepairDecision) => Promise<boolean>;
}

/**
 * Rehearse; on failure Repair the failing Step and rehearse again, at most `attempts` Repairs.
 * Mutates `plan` (Fingerprints, fixes, Repairs). Screenshots come from the final passing run.
 */
export async function rehearse(plan: Plan, o: RehearseOptions & RehearseHooks & { repairer?: Repairer; attempts: number }): Promise<RehearsalReport> {
  const rounds: Round[] = [];
  for (let n = 0; ; n++) {
    let setup: RehearsalProgress['setup'] = 'pending';
    const steps: StepState[] = plan.steps.map(() => 'pending');
    const emit = (proposal?: RepairDecision) => o.onProgress?.({ round: n, setup, steps: [...steps], proposal });
    o.log(n === 0 ? '• Rehearsing …' : `• Rehearsing again (after Repair ${n}) …`);
    const run = await rehearseOnce(plan, {
      ...o,
      onStep: (i, state) => {
        if (i < 0) {
          setup = state;
          if (state === 'failed') steps.fill('not-reached');
        } else {
          steps[i] = state;
          if (state === 'failed') steps.fill('not-reached', i + 1);
        }
        emit();
      },
    });
    const round: Round = { run };
    rounds.push(round);
    if (run.passed) { o.log(`  ✓ all ${plan.steps.length} Steps passed`); o.onRound?.(round); return { passed: true, rounds }; }
    if (!o.repairer || n >= o.attempts) { o.onRound?.(round); return { passed: false, rounds }; }
    const f = run.failure!;
    const before = f.step < 0 ? plan.setup ?? [] : plan.steps[f.step];
    o.log(`• Repairing ${f.step < 0 ? 'Setup' : `Step ${f.step + 1}`} …`);
    let after: Step | Action[];
    try {
      after = await o.repairer.repair(plan, f);
    } catch (e) {
      round.repairError = (e as Error).message;
      o.log(`  ✗ Repair failed: ${round.repairError.split('\n')[0]}`);
      o.onRound?.(round);
      return { passed: false, rounds };
    }
    round.repair = { step: f.step, before: structuredClone(before), after: structuredClone(after) };
    const decision: RepairDecision = { step: f.step, repair: round.repair, failure: f };
    if (o.decide) emit(decision);
    round.accepted = o.decide ? await o.decide(decision) : true;
    o.onRound?.(round);
    if (!round.accepted) { o.log('  ✗ Repair rejected'); return { passed: false, rounds }; }
    if (f.step < 0) plan.setup = after as Action[];
    else plan.steps[f.step] = after as Step;
  }
}
