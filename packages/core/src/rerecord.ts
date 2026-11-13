// Re-recording one Step: its segment is spliced into the stored Recording; every other Step is kept frame for frame.
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { Actor } from './engine/actor.ts';
import type { BrowserConfig, SessionOptions } from './engine/browser.ts';
import { openSession } from './engine/browser.ts';
import { Screencast } from './engine/capture.ts';
import { OVERLAY } from './engine/overlay.ts';
import { ffmpeg } from './ffmpeg.ts';
import type { Plan } from './plan/types.ts';
import type { Recording, TimelineEntry } from './record.ts';
import { filmStep } from './record.ts';
import type { Clip } from './voice/types.ts';

/** Digests of what a Recording depends on. Fingerprints are left out: they only change how a Step is found. */
export interface PlanHashes {
  setup: string;
  steps: string[];
}

/** A Recording persisted with `saveRecording`. */
export interface StoredRecording {
  videoPath: string;
  hashes: PlanHashes;
  timeline: TimelineEntry[];
}

function digest(v: unknown): string {
  const json = JSON.stringify(v, (k, x: unknown) => (k === 'fingerprint' || k === 'toFingerprint' ? undefined : x));
  return createHash('sha256').update(json).digest('hex');
}

export function planHashes(plan: Plan): PlanHashes {
  return { setup: digest([plan.startPath, plan.setup ?? []]), steps: plan.steps.map((s) => digest(s)) };
}

/** Why Step `i` cannot be re-recorded alone against this Recording, or undefined when it can. */
export function rerecordBlocker(stored: StoredRecording, plan: Plan, i: number): string | undefined {
  if (i < 0 || i >= plan.steps.length) return `there is no Step ${i + 1}`;
  const now = planHashes(plan);
  if (stored.hashes.steps.length !== now.steps.length || stored.timeline.length !== now.steps.length) {
    return 'the Plan has a different number of Steps; render the Demo again';
  }
  if (stored.hashes.setup !== now.setup) return 'Setup or the start page changed; render the Demo again';
  const others = now.steps.flatMap((h, k) => (k !== i && h !== stored.hashes.steps[k] ? [k + 1] : []));
  if (others.length) return `Step ${others.join(', ')} changed since the Recording; render the Demo again`;
  return undefined;
}

const isEntry = (e: unknown): e is TimelineEntry =>
  typeof e === 'object' &&
  e !== null &&
  typeof (e as TimelineEntry).start === 'number' &&
  typeof (e as TimelineEntry).end === 'number' &&
  typeof (e as TimelineEntry).duration === 'number' &&
  typeof (e as TimelineEntry).narration === 'string';

function isState(v: unknown): v is { hashes: PlanHashes; timeline: TimelineEntry[] } {
  if (typeof v !== 'object' || v === null) return false;
  const s = v as { hashes?: Partial<PlanHashes>; timeline?: unknown };
  return (
    typeof s.hashes?.setup === 'string' &&
    Array.isArray(s.hashes.steps) &&
    s.hashes.steps.every((h) => typeof h === 'string') &&
    Array.isArray(s.timeline) &&
    s.timeline.every(isEntry)
  );
}

/** Stores the Recording as `recording.mp4` + `state.json` in `dir`. */
export function saveRecording(dir: string, plan: Plan, rec: Recording): void {
  mkdirSync(dir, { recursive: true });
  const video = path.join(dir, 'recording.mp4');
  if (path.resolve(rec.videoPath) !== path.resolve(video)) copyFileSync(rec.videoPath, video);
  writeFileSync(path.join(dir, 'state.json'), JSON.stringify({ hashes: planHashes(plan), timeline: rec.timeline }, null, 2) + '\n');
}

export function loadRecording(dir: string): StoredRecording | undefined {
  const file = path.join(dir, 'state.json');
  const video = path.join(dir, 'recording.mp4');
  if (!existsSync(file) || !existsSync(video)) return undefined;
  const raw: unknown = JSON.parse(readFileSync(file, 'utf8'));
  if (!isState(raw)) return undefined;
  return { videoPath: video, hashes: raw.hashes, timeline: raw.timeline };
}

export interface RerecordOptions {
  browser: BrowserConfig;
  session: SessionOptions;
  baseUrl: string;
  outWidth: number;
  workDir: string;
  /** Refresh this Step's Guide screenshot here, from the end of the new take. */
  shotFile?: string;
}

/**
 * Films Step `i` again, paced, after replaying everything before it unfilmed, and splices the new segment
 * into the stored video. Throws without touching anything when the Recording no longer applies.
 */
export async function rerecordStep(plan: Plan, clips: Clip[], i: number, stored: StoredRecording, o: RerecordOptions): Promise<Recording> {
  const blocker = rerecordBlocker(stored, plan, i);
  const step = plan.steps[i];
  const clip = clips[i];
  const old = stored.timeline[i];
  if (blocker) throw new Error(`Cannot re-record Step ${i + 1}: ${blocker}`);
  if (!step || !clip || !old) throw new Error(`Cannot re-record Step ${i + 1}: no such Step`);

  const session = await openSession(o.browser, o.session);
  const { page, viewport, dpr } = session;
  try {
    await page.addInitScript(OVERLAY);
    const quiet = new Actor({ page, viewport, baseUrl: o.baseUrl, paced: false });
    const replay = async (where: string, run: () => Promise<void>) => {
      try {
        await run();
      } catch (e) {
        throw new Error(`Cannot re-record Step ${i + 1}: ${where} no longer runs against the Target App (${(e as Error).message.split('\n')[0]})`);
      }
    };
    await replay('the start page', () => quiet.perform({ action: 'goto', path: plan.startPath }));
    for (const a of plan.setup ?? []) await replay('Setup', () => quiet.perform(a));
    for (const [k, prior] of plan.steps.slice(0, i).entries()) {
      for (const a of prior.actions) await replay(`Step ${k + 1}`, () => quiet.perform(a));
    }

    const actor = new Actor({ page, viewport, baseUrl: o.baseUrl, paced: true });
    const sc = await Screencast.start(page, path.join(o.workDir, 'frames'));
    await sleep(500);
    const seg = await filmStep(actor, sc, step, clip, i);
    const segFile = path.join(o.workDir, 'segment.mp4');
    await sc.stop(segFile, { width: Math.round(viewport.width * dpr), height: Math.round(viewport.height * dpr), outWidth: o.outWidth });
    if (o.shotFile) {
      await actor.caption('');
      await actor.ring(actor.lastBox);
      await sleep(400); // the ring animates in
      await page.screenshot({ path: o.shotFile, scale: 'css' });
    }

    const videoPath = path.join(o.workDir, 'recording.mp4');
    splice(stored.videoPath, segFile, videoPath, { oldStart: old.start, oldEnd: old.end, newStart: seg.start, newEnd: seg.end });
    const newLen = seg.end - seg.start;
    const delta = newLen - (old.end - old.start);
    const timeline = stored.timeline.map((t, k): TimelineEntry =>
      k === i
        ? { start: old.start, end: old.start + newLen, duration: seg.duration, narration: step.narration }
        : k > i
          ? { ...t, start: t.start + delta, end: t.end + delta }
          : t,
    );
    return { videoPath, timeline };
  } finally {
    await session.close();
  }
}

/** Replaces [oldStart, oldEnd) of `prev` with [newStart, newEnd) of `seg`; the rest is kept frame for frame. */
function splice(prev: string, seg: string, out: string, t: { oldStart: number; oldEnd: number; newStart: number; newEnd: number }): void {
  const graph = [
    '[0:v]split=2[pre][post]',
    `[pre]trim=end=${t.oldStart.toFixed(3)},setpts=PTS-STARTPTS[a]`,
    `[1:v]trim=start=${t.newStart.toFixed(3)}:end=${t.newEnd.toFixed(3)},setpts=PTS-STARTPTS[m]`,
    `[post]trim=start=${t.oldEnd.toFixed(3)},setpts=PTS-STARTPTS[b]`,
    '[a][m][b]concat=n=3:v=1:a=0[v]',
  ].join(';');
  ffmpeg(
    ['-i', prev, '-i', seg, '-filter_complex', graph, '-map', '[v]', '-c:v', 'libx264', '-preset', 'medium', '-crf', '16',
      '-tune', 'stillimage', '-pix_fmt', 'yuv420p', '-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709', '-an', out],
    'rerecord',
  );
}
