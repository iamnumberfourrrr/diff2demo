// Recording: perform a rehearsed Plan paced to its Narration clips, capturing a silent video.
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import type { Plan, Step } from './plan/types.ts';
import type { Clip } from './voice/types.ts';
import type { BrowserConfig, SessionOptions } from './engine/browser.ts';
import { openSession } from './engine/browser.ts';
import { Actor } from './engine/actor.ts';
import { OVERLAY } from './engine/overlay.ts';
import { Screencast } from './engine/capture.ts';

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

export interface RecordOptions {
  browser: BrowserConfig;
  session: SessionOptions;
  baseUrl: string;
  workDir: string;
  outWidth: number;
  log: (line: string) => void;
}

/** Pause after each Narration before the next Step. */
const BREATH = 0.35;

/** Films one Step paced to its Narration clip; returns its place on the Screencast clock. */
export async function filmStep(actor: Actor, sc: Screencast, step: Step, clip: Clip, i: number): Promise<TimelineEntry> {
  const start = sc.now();
  await actor.caption(step.narration);
  actor.narrationEnds = Date.now() + clip.duration * 1000;
  for (const a of step.actions) {
    try {
      await actor.perform(a);
    } catch (e) {
      // Never film a failed Step (ADR 0005): the Target App behaved differently than in Rehearsal.
      throw new Error(`Step ${i + 1} failed during Recording although it passed Rehearsal: ${(e as Error).message.split('\n')[0]}`);
    }
  }
  const remaining = clip.duration + BREATH - (sc.now() - start);
  if (remaining > 0) await sleep(remaining * 1000);
  await actor.ring(null);
  return { start, end: sc.now(), duration: clip.duration, narration: step.narration };
}

export async function record(plan: Plan, clips: Clip[], o: RecordOptions): Promise<Recording> {
  const session = await openSession(o.browser, o.session);
  const { page, viewport, dpr } = session;
  try {
    await page.addInitScript(OVERLAY);
    const actor = new Actor({ page, viewport, baseUrl: o.baseUrl, paced: true });
    await actor.perform({ action: 'goto', path: plan.startPath });
    for (const a of plan.setup ?? []) await actor.perform(a);

    const sc = await Screencast.start(page, path.join(o.workDir, 'frames'));
    await sleep(500);
    const timeline: TimelineEntry[] = [];
    for (const [i, step] of plan.steps.entries()) {
      o.log(`  [${i + 1}/${plan.steps.length}] ${step.actions.map((a) => a.action).join(', ') || 'narration only'}`);
      timeline.push(await filmStep(actor, sc, step, clips[i], i));
    }
    await actor.caption('');
    await sleep(900);
    const videoPath = path.join(o.workDir, 'recording.mp4');
    await sc.stop(videoPath, { width: Math.round(viewport.width * dpr), height: Math.round(viewport.height * dpr), outWidth: o.outWidth });
    return { videoPath, timeline };
  } finally {
    await session.close();
  }
}
