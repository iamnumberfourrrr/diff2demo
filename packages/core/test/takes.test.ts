import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { Plan } from '../src/plan/types.ts';
import { beforeDigest, stepDigest, takeStatuses, type Take } from '../src/takes.ts';

const plan = (): Plan => ({
  version: 2, title: 'x', startPath: '/',
  steps: [
    { narration: 'One.', actions: [{ action: 'click', selector: '#a' }] },
    { narration: 'Two.', actions: [{ action: 'click', selector: '#b' }] },
    { narration: 'Three.', actions: [{ action: 'highlight', selector: '#c' }] },
  ],
});

/** Takes as if every Step of `p` had just been filmed, each 3 s long with its Step spanning 0.3–2.8 s. */
function filmed(p: Plan): Take[] {
  return p.steps.map((s, i) => ({
    index: i, file: `step-${i + 1}.mp4`, length: 3, start: 0.3, end: 2.8, narration: 2,
    step: stepDigest(s), before: beforeDigest(p, i), at: '2026-01-01T00:00:00Z',
  }));
}

test('a Step whose Narration or Actions changed has a stale Take; the others stay fresh', () => {
  const p = plan();
  const takes = filmed(p);
  p.steps[1].narration = 'Two, reworded.';
  const s = takeStatuses(p, { takes });
  assert.deepEqual(s.map((x) => x.state), ['fresh', 'stale', 'fresh']);
  assert.equal(s[1].take?.file, 'step-2.mp4');
});

test('Fingerprints never make a Take stale', () => {
  const p = plan();
  const takes = filmed(p);
  const a = p.steps[0].actions[0];
  if (a.action === 'click') a.fingerprint = { tag: 'button', box: { x: 1, y: 2, width: 3, height: 4 } };
  assert.equal(takeStatuses(p, { takes })[0].state, 'fresh');
});

test('Takes follow their Steps when a Step is inserted before them', () => {
  const p = plan();
  const takes = filmed(p);
  p.steps.splice(1, 0, { narration: 'New.', actions: [] });
  const s = takeStatuses(p, { takes });
  assert.deepEqual(s.map((x) => x.state), ['fresh', 'missing', 'fresh', 'fresh']);
  assert.deepEqual(s.map((x) => x.take?.file ?? null), ['step-1.mp4', null, 'step-2.mp4', 'step-3.mp4']);
  // The new Step changed what leads up to the later Takes: they may not follow on smoothly.
  assert.deepEqual(s.map((x) => x.drifted ?? false), [false, false, true, true]);
});

test('a Narration clip longer than its Take makes the Take stale', () => {
  const p = plan();
  const s = takeStatuses(p, { takes: filmed(p) }, [undefined, 2.4, 2.7]);
  assert.deepEqual(s.map((x) => x.state), ['fresh', 'fresh', 'stale']);
});
