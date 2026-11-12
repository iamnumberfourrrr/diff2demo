import { test } from 'node:test';
import assert from 'node:assert/strict';
import { validatePlan } from '../src/plan/validate.ts';

test('a v1 plan is rejected with a pointer to the v2 format', () => {
  const v1 = { title: 'x', startPath: '/', steps: [{ say: 'Hello.', action: 'wait' }] };
  assert.throws(() => validatePlan(v1), /v1 plan.*Plan v2/);
});

test('validation lists every problem at once', () => {
  const bad = { version: 2, title: 'x', startPath: '/', steps: [{ narration: '', actions: [{ action: 'fill', selector: '#a' }, { action: 'teleport' }] }] };
  assert.throws(() => validatePlan(bad), (e: Error) =>
    /narration/.test(e.message) && /needs string "value"/.test(e.message) && /unknown action "teleport"/.test(e.message));
});

test('fill with an empty value (clearing a field) is valid', () => {
  assert.doesNotThrow(() => validatePlan({ version: 2, title: 'x', startPath: '/', steps: [{ narration: 'Clear it.', actions: [{ action: 'fill', selector: '#q', value: '' }] }] }));
});

test('"at" outside the element box is rejected', () => {
  assert.throws(() => validatePlan({ version: 2, title: 'x', startPath: '/', steps: [{ narration: 'Look.', actions: [{ action: 'highlight', selector: '#a', at: [1.5, 0] }] }] }), /"at" must be/);
});
