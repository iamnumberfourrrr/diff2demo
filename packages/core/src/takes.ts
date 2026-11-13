// Takes: a Plan is recorded Step by Step (ADR 0008). Each Step is filmed into its own Take, paced to its Narration;
// the Steps before it are replayed unfilmed to reach its starting state. A Step that fails is never filmed: its frames
// are thrown away, a Fingerprint match or a Repair fixes it, and it is filmed again.
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import type { Page } from 'playwright';
import type { Action, Fingerprint, Plan, Step } from './plan/types.ts';
import type { BrowserConfig, SessionOptions } from './engine/browser.ts';
import { openSession } from './engine/browser.ts';
import { Actor, ActionError } from './engine/actor.ts';
import type { TargetField } from './engine/actor.ts';
import { OVERLAY } from './engine/overlay.ts';
import { Screencast } from './engine/capture.ts';
import { captureFingerprint, findByFingerprint, observe } from './engine/locate.ts';
import { ffmpeg, probeVideo } from './ffmpeg.ts';
import type { Clip } from './voice/types.ts';

// ---- the joined Recording ----

/** A Step's place in the Recording, in seconds from its start. */
export interface TimelineEntry {
  start: number;
  end: number;
  /** Narration clip length. */
  duration: number;
  narration: string;
}

export interface Recording {
  videoPath: string;
  timeline: TimelineEntry[];
}

// ---- stored Takes ----

/** One Step filmed on its own. */
export interface Take {
  /** The Step it was filmed for, when filmed (Steps can move later; `step` finds it again). */
  index: number;
  /** Video file name in the Takes directory. */
  file: string;
  /** Guide screenshot file name in the Takes directory. */
  shot?: string;
  /** Seconds of video. */
  length: number;
  /** Where the Step begins and ends in the video, seconds; around it are a short lead-in and the pause after. */
  start: number;
  end: number;
  /** Length of the Narration clip it was paced to, seconds. */
  narration: number;
  /** Digest of the Step it shows (Narration and Actions). */
  step: string;
  /** Digest of what led up to it: start page, Setup and earlier Steps' Actions. */
  before: string;
  /** ISO 8601. */
  at: string;
}

export interface TakeSet {
  takes: Take[];
}

/** Fingerprints only change how an element is found, never what is shown. */
function digest(v: unknown): string {
  const json = JSON.stringify(v, (k, x: unknown) => (k === 'fingerprint' || k === 'toFingerprint' ? undefined : x));
  return createHash('sha256').update(json).digest('hex').slice(0, 16);
}

export const stepDigest = (step: Step): string => digest(step);
export const beforeDigest = (plan: Plan, i: number): string =>
  digest([plan.startPath, plan.setup ?? [], plan.steps.slice(0, i).map((s) => s.actions)]);

const TAKES_FILE = 'takes.json';

export function loadTakes(dir: string): TakeSet {
  const file = path.join(dir, TAKES_FILE);
  if (!existsSync(file)) return { takes: [] };
  const raw = JSON.parse(readFileSync(file, 'utf8')) as Partial<TakeSet>;
  const takes = Array.isArray(raw.takes) ? raw.takes : [];
  return { takes: takes.filter((t) => typeof t?.file === 'string' && existsSync(path.join(dir, t.file))) };
}

function saveTakes(dir: string, set: TakeSet): void {
  mkdirSync(dir, { recursive: true });
  const file = path.join(dir, TAKES_FILE);
  writeFileSync(`${file}.tmp`, JSON.stringify(set, null, 2) + '\n');
  renameSync(`${file}.tmp`, file);
}

export interface TakeStatus {
  take: Take | null;
  /** missing: never filmed; stale: filmed, but the Step or its Narration changed since; fresh: shows the Step as it is. */
  state: 'missing' | 'stale' | 'fresh';
  reason?: string;
  /** Fresh, but Setup or an earlier Step's Actions changed since: it may not follow on from the Take before it. */
  drifted?: boolean;
}

/** The Take of every Step. `clipLengths` (per Step, when known) catches Narration that outgrew its Take. */
export function takeStatuses(plan: Plan, set: TakeSet, clipLengths: (number | undefined)[] = []): TakeStatus[] {
  const used = new Set<Take>();
  const digests = plan.steps.map(stepDigest);
  // Same Step, same place first; then the same Step wherever it moved to.
  const found: (Take | undefined)[] = digests.map((d, i) => {
    const t = set.takes.find((x) => x.step === d && x.index === i);
    if (t) used.add(t);
    return t;
  });
  digests.forEach((d, i) => {
    if (found[i]) return;
    const t = set.takes.find((x) => x.step === d && !used.has(x));
    if (t) { used.add(t); found[i] = t; }
  });
  return plan.steps.map((_, i): TakeStatus => {
    const t = found[i];
    if (!t) {
      const old = set.takes.find((x) => x.index === i && !used.has(x));
      return old ? { take: old, state: 'stale', reason: 'The Step changed since it was filmed' } : { take: null, state: 'missing' };
    }
    const clip = clipLengths[i];
    if (clip !== undefined && clip > t.end - t.start + 0.15) {
      return { take: t, state: 'stale', reason: `Its Narration is now ${clip.toFixed(1)} s, longer than the Take` };
    }
    return t.before === beforeDigest(plan, i) ? { take: t, state: 'fresh' } : { take: t, state: 'fresh', drifted: true };
  });
}

// ---- recording ----

export interface Failure {
  /** Step index, or -1 for Setup. */
  step: number;
  action: number;
  error: string;
  url: string;
  /** Accessibility tree of the page (or the frame the target is in) at the failure. */
  observation: string;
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

export interface RepairDecision {
  step: number;
  repair: RepairRecord;
  failure: Failure;
}

/** What happens to each Step in a recording run. */
export type TakeRunState = 'idle' | 'pending' | 'replaying' | 'replayed' | 'filming' | 'filmed' | 'failed' | 'not-reached';

export interface RecordProgress {
  setup: 'pending' | 'running' | 'passed' | 'failed';
  steps: TakeRunState[];
  /** Present while a Repair waits for `decide`. */
  proposal?: RepairDecision;
}

export interface RecordReport {
  passed: boolean;
  /** Steps filmed into new Takes, in order. */
  filmed: number[];
  failure?: Failure;
  fingerprintFixes: string[];
  repairs: (RepairRecord & { accepted: boolean })[];
  repairError?: string;
}

export interface RecordOptions {
  browser: BrowserConfig;
  session: SessionOptions;
  baseUrl: string;
  outWidth: number;
  log: (line: string) => void;
  /** Takes directory. */
  dir: string;
  /** Steps to film. Every Step before the last of them that is not filmed is replayed unfilmed. */
  steps: number[];
  /** The Narration clip a Step is paced to (asked again after a Repair changes the Step). */
  narrate: (i: number, step: Step) => Promise<Clip>;
  repairer?: Repairer;
  /** Most Repairs in this run. */
  attempts: number;
  /** Throws to stop between Steps (cancel). */
  check?: () => void;
  /** Aborted by Cancel: wakes sleeps and waits mid-Step, so a cancel lands at once. */
  signal?: AbortSignal;
  onProgress?: (p: RecordProgress) => void;
  /** After every new Take is stored (the Plan may carry new Fingerprints or fixes: save it). */
  onTake?: (i: number, take: Take) => void;
  /** Asked before a Repair is applied; false stops the run. Absent: auto-accept (CLI). */
  decide?: (decision: RepairDecision) => Promise<boolean>;
  /** Asked when a Repair is applied: the run continues with the Plan as changed. */
  onRepair?: (r: RepairRecord & { accepted: boolean }) => void;
}

/** The video starts this long before the Step does, and holds this long after its Narration. */
const LEAD_IN = 0.25, BREATH = 0.35, TAIL = 0.9;
/** A selector fixed by Fingerprint mid-take means filming that Step again; this bounds it. */
const MAX_RETAKES = 3;

/** A target was found again by Fingerprint while filming: the frames are discarded and the Step filmed again. */
class Retake extends Error {}

/** `check` or the Cancel `signal` stopped the run: passes through untouched. */
class Halt extends Error {}

function setFingerprint(a: Action, field: TargetField, fp: Fingerprint): void {
  if (field === 'to' && a.action === 'drag') a.toFingerprint = fp;
  else if ('selector' in a) a.fingerprint = fp;
}

const where = (i: number) => (i < 0 ? 'Setup' : `Step ${i + 1}`);

/**
 * Films `o.steps` into Takes, Repairing a failing Step (at most `attempts` times) and filming it again.
 * Mutates `plan`: Fingerprints, Fingerprint fixes and accepted Repairs.
 */
export async function recordTakes(plan: Plan, o: RecordOptions): Promise<RecordReport> {
  const todo = new Set(o.steps.filter((i) => i >= 0 && i < plan.steps.length));
  const report: RecordReport = { passed: false, filmed: [], fingerprintFixes: [], repairs: [] };
  if (!todo.size) return { ...report, passed: true };
  const retakes = new Map<number, number>();
  for (let repairs = 0; ;) {
    o.check?.();
    const run = await filmRun(plan, todo, o, report);
    if (!run.failure) return { ...report, passed: true };
    if (run.retake !== undefined) {
      const n = (retakes.get(run.retake) ?? 0) + 1;
      retakes.set(run.retake, n);
      if (n <= MAX_RETAKES) continue;
    }
    const f = run.failure;
    report.failure = f;
    if (!o.repairer || repairs >= o.attempts) return report;
    const before = f.step < 0 ? plan.setup ?? [] : plan.steps[f.step];
    o.log(`• Repairing ${where(f.step)} …`);
    let after: Step | Action[];
    try {
      after = o.signal
        ? await Promise.race([o.repairer.repair(plan, f), abortOf(o.signal)])
        : await o.repairer.repair(plan, f);
    } catch (e) {
      if (o.signal?.aborted) throw new Halt('stopped', { cause: e });
      report.repairError = (e as Error).message;
      o.log(`  ✗ Repair failed: ${report.repairError.split('\n')[0]}`);
      return report;
    }
    const record: RepairRecord = { step: f.step, before: structuredClone(before), after: structuredClone(after) };
    if (o.decide) o.onProgress?.({ setup: f.step < 0 ? 'failed' : 'passed', steps: run.states, proposal: { step: f.step, repair: record, failure: f } });
    const accepted = o.decide ? await o.decide({ step: f.step, repair: record, failure: f }) : true;
    report.repairs.push({ ...record, accepted });
    o.onRepair?.({ ...record, accepted });
    if (!accepted) { o.log('  ✗ Repair rejected'); return report; }
    if (f.step < 0) plan.setup = after as Action[];
    else {
      plan.steps[f.step] = after as Step;
      todo.add(f.step); // its Take, if any, no longer shows the Step
    }
    delete report.failure;
    repairs++;
  }
}

interface RunResult {
  failure?: Failure;
  /** Set when the failure is a Fingerprint fix mid-take: film that Step again. */
  retake?: number;
  states: TakeRunState[];
}

/** One browser session: replay up to each Step in `todo`, film it, store the Take. Removes filmed Steps from `todo`. */
async function filmRun(plan: Plan, todo: Set<number>, o: RecordOptions, report: RecordReport): Promise<RunResult> {
  const last = Math.max(...todo);
  const states: TakeRunState[] = plan.steps.map((_, i) => (todo.has(i) || i < last ? 'pending' : 'idle'));
  let setup: RecordProgress['setup'] = 'pending';
  const emit = () => o.onProgress?.({ setup, steps: [...states] });
  // Narration first: a voice failure stops the run, it is never a Step failure.
  const clips = new Map<number, Clip>();
  for (const i of [...todo].sort((a, b) => a - b)) {
    const job = o.narrate(i, plan.steps[i]);
    clips.set(i, o.signal ? await Promise.race([job, abortOf(o.signal)]) : await job);
  }
  emit();

  const session = await openSession(o.browser, o.session);
  const { page, viewport, dpr } = session;
  await page.addInitScript(OVERLAY);
  const actor = new Actor({
    page, viewport, baseUrl: o.baseUrl, paced: false, signal: o.signal,
    onTarget: async (a, field, loc, box) => setFingerprint(a, field, await captureFingerprint(loc, box)),
  });
  let at = { step: -1, action: 0 };

  /** Performs one Action; unfilmed, a target missing from its selector is looked for by Fingerprint at once. */
  const attempt = async (i: number, j: number, a: Action) => {
    at = { step: i, action: j };
    if (o.signal?.aborted) throw new Halt('stopped', { cause: new Error('Cancelled') });
    try {
      await actor.perform(a);
    } catch (e) {
      if (o.signal?.aborted || (e instanceof Error && e.message === 'Cancelled')) throw new Halt('stopped', { cause: e });
      if (!(e instanceof ActionError) || e.kind !== 'not-found' || (e.field !== 'selector' && e.field !== 'to')) throw e;
      const fp = e.field === 'to' ? (a.action === 'drag' ? a.toFingerprint : undefined) : ('fingerprint' in a ? a.fingerprint : undefined);
      const old = e.selector!;
      const found = fp && (await findByFingerprint(page, old, fp));
      if (!found || found === old) throw e;
      if (e.field === 'to' && a.action === 'drag') a.to = found;
      else if ('selector' in a) a.selector = found;
      const fix = `${where(i)}, action ${j + 1}: ${old} → ${found} (matched by Fingerprint)`;
      report.fingerprintFixes.push(fix);
      o.log(`    ~ ${fix}`);
      // Filming already showed the search; the Step is filmed again with the fixed selector.
      if (actor.paced) throw new Retake(fix);
      await actor.perform(a);
    }
  };

  try {
    try {
      await actor.perform({ action: 'goto', path: plan.startPath });
      setup = 'running';
      emit();
      for (const [j, a] of (plan.setup ?? []).entries()) await attempt(-1, j, a);
      setup = 'passed';
      emit();
      for (let i = 0; i <= last; i++) {
        try {
          o.check?.();
        } catch (e) {
          throw new Halt('stopped', { cause: e });
        }
        const step = plan.steps[i];
        if (!todo.has(i)) {
          states[i] = 'replaying';
          emit();
          for (const [j, a] of step.actions.entries()) await attempt(i, j, a);
          states[i] = 'replayed';
          emit();
          continue;
        }
        o.log(`  [${i + 1}/${plan.steps.length}] filming ${step.actions.map((a) => a.action).join(', ') || 'narration only'}`);
        const clip = clips.get(i)!;
        states[i] = 'filming';
        emit();
        const take = await filmTake(plan, i, clip, actor, page, { viewport, dpr }, attempt, o);
        todo.delete(i);
        report.filmed.push(i);
        states[i] = 'filmed';
        emit();
        o.onTake?.(i, take);
      }
      return { states };
    } catch (e) {
      if (e instanceof Halt) throw e.cause;
      const err = e as Error;
      const failedAction = at.step < 0 ? plan.setup?.[at.action] : plan.steps[at.step]?.actions[at.action];
      const failure: Failure = {
        ...at,
        error: err.message.split('\n')[0],
        url: page.url(),
        observation: e instanceof Retake ? '' : await observe(page, failedAction && 'selector' in failedAction ? failedAction.selector : undefined),
      };
      if (at.step < 0) setup = 'failed';
      else {
        states[at.step] = 'failed';
        for (let k = at.step + 1; k < states.length; k++) if (states[k] !== 'idle') states[k] = 'not-reached';
      }
      emit();
      if (e instanceof Retake) {
        o.log(`  ↻ filming ${where(at.step)} again`);
        return { failure, retake: at.step, states };
      }
      o.log(`    ✗ ${where(at.step)}, action ${at.action + 1}: ${failure.error}`);
      return { failure, states };
    }
  } finally {
    await session.close();
  }
}

/** Films Step `i` from where the page is now; stores and returns its Take. Throws (nothing stored) when an Action fails. */
async function filmTake(
  plan: Plan, i: number, clip: Clip, actor: Actor, page: Page, size: { viewport: { width: number; height: number }; dpr: number },
  attempt: (i: number, j: number, a: Action) => Promise<void>, o: RecordOptions,
): Promise<Take> {
  const step = plan.steps[i];
  const id = `step-${String(i + 1).padStart(2, '0')}-${Date.now().toString(36)}`;
  mkdirSync(o.dir, { recursive: true });
  await actor.caption(step.narration);
  const sc = await Screencast.start(page, path.join(o.dir, `.${id}-frames`)).catch((e: Error) => { throw new Halt('capture', { cause: e }); });
  actor.paced = true;
  actor.cutter = sc;
  actor.lastBox = null;
  let start = 0, end = 0;
  try {
    await sleep(LEAD_IN * 1000);
    start = sc.now();
    actor.narrationEnds = Date.now() + clip.duration * 1000;
    for (const [j, a] of step.actions.entries()) await attempt(i, j, a);
    const remaining = clip.duration + BREATH - (sc.now() - start);
    if (remaining > 0) await sleep(remaining * 1000);
    end = sc.now();
    if (i === plan.steps.length - 1) {
      await actor.caption('');
      await sleep(TAIL * 1000);
    }
  } catch (e) {
    await sc.discard();
    throw e;
  } finally {
    actor.paced = false;
    actor.cutter = null;
  }
  const file = `${id}.mp4`;
  await sc.stop(path.join(o.dir, file), { width: Math.round(size.viewport.width * size.dpr), height: Math.round(size.viewport.height * size.dpr), outWidth: o.outWidth })
    .catch((e: Error) => { throw new Halt('capture', { cause: e }); });

  // Guide screenshot, unfilmed: the Step's end state with its last target ringed.
  const shot = `${id}.png`;
  await actor.caption('');
  await actor.ring(actor.lastBox);
  await sleep(400); // the ring animates in
  await page.screenshot({ path: path.join(o.dir, shot), scale: 'css' }).catch(() => {});
  await actor.ring(null);

  const take: Take = {
    index: i, file, shot: existsSync(path.join(o.dir, shot)) ? shot : undefined,
    length: probeVideo(path.join(o.dir, file)).duration, start, end, narration: clip.duration,
    step: stepDigest(step), before: beforeDigest(plan, i), at: new Date().toISOString(),
  };
  const set = loadTakes(o.dir);
  const old = takeStatuses(plan, set)[i]?.take;
  const replaced = set.takes.filter((t) => t === old);
  set.takes = [...set.takes.filter((t) => t !== old), take];
  saveTakes(o.dir, set);
  for (const t of replaced) removeTakeFiles(o.dir, t);
  return take;
}

function removeTakeFiles(dir: string, t: Take): void {
  rmSync(path.join(dir, t.file), { force: true });
  if (t.shot) rmSync(path.join(dir, t.shot), { force: true });
}

/** Drops Takes that match no Step of the Plan any more (and their files). */
export function pruneTakes(dir: string, plan: Plan): void {
  const set = loadTakes(dir);
  const keep = new Set(takeStatuses(plan, set).flatMap((s) => (s.take ? [s.take] : [])));
  const gone = set.takes.filter((t) => !keep.has(t));
  if (!gone.length) return;
  saveTakes(dir, { takes: set.takes.filter((t) => keep.has(t)) });
  for (const t of gone) removeTakeFiles(dir, t);
}

// ---- joining ----

/** Steps that still need filming before the Takes can be joined, with why. */
export function missingTakes(plan: Plan, set: TakeSet, clipLengths: (number | undefined)[] = []): { step: number; why: string }[] {
  return takeStatuses(plan, set, clipLengths).flatMap((s, i) =>
    s.state === 'fresh' ? [] : [{ step: i, why: s.state === 'missing' ? 'not filmed yet' : s.reason ?? 'changed' }]);
}

/** Joins the fresh Take of every Step, in order, into one Recording at `out`. */
export function joinTakes(plan: Plan, dir: string, clips: Clip[], out: string): Recording {
  const set = loadTakes(dir);
  const problems = missingTakes(plan, set, clips.map((c) => c.duration));
  if (problems.length) {
    throw new Error(`Record these Steps first: ${problems.map((p) => `Step ${p.step + 1} (${p.why})`).join('; ')}`);
  }
  const takes = takeStatuses(plan, set).map((s) => s.take!);
  const files = takes.map((t) => path.join(dir, t.file));
  const sizes = files.map(probeVideo);
  const { width, height } = sizes[0]!;
  if (sizes.every((s) => s.width === width && s.height === height)) {
    const list = `${out}.ffconcat`;
    writeFileSync(list, ['ffconcat version 1.0', ...files.map((f) => `file '${f.replace(/'/g, "'\\''")}'`)].join('\n'));
    try {
      ffmpeg(['-f', 'concat', '-safe', '0', '-i', list, '-c', 'copy', '-an', out], 'join');
    } finally {
      rmSync(list, { force: true });
    }
  } else {
    // Takes filmed at different sizes (an attached window was resized): fit each into the first one's frame.
    const fit = files.map((_, k) =>
      `[${k}:v]scale=${width}:${height}:force_original_aspect_ratio=decrease,pad=${width}:${height}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps=30[v${k}]`);
    const graph = [...fit, files.map((_, k) => `[v${k}]`).join('') + `concat=n=${files.length}:v=1:a=0[v]`].join(';');
    ffmpeg([...files.flatMap((f) => ['-i', f]), '-filter_complex', graph, '-map', '[v]', '-c:v', 'libx264', '-preset', 'medium',
      '-crf', '16', '-tune', 'stillimage', '-pix_fmt', 'yuv420p', '-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709', '-an', out], 'join');
  }
  let base = 0;
  const timeline = takes.map((t, i): TimelineEntry => {
    const entry = { start: base + t.start, end: base + t.end, duration: clips[i]!.duration, narration: plan.steps[i]!.narration };
    base += sizes[i]!.duration;
    return entry;
  });
  return { videoPath: out, timeline };
}

/** Rejects when `signal` aborts (Cancel); never resolves otherwise. */
function abortOf(signal: AbortSignal): Promise<never> {
  if (signal.aborted) return Promise.reject(new Error('Cancelled'));
  const { promise, reject } = Promise.withResolvers<never>();
  signal.addEventListener('abort', () => reject(new Error('Cancelled')), { once: true });
  return promise;
}
/** Guide screenshot per Step, from its Take ('' when none). */
export function takeShots(plan: Plan, dir: string): string[] {
  return takeStatuses(plan, loadTakes(dir)).map((s) => (s.take?.shot ? path.join(dir, s.take.shot) : ''));
}
