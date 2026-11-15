import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Bus, Queue } from '../server/jobs.ts';
import { MJPEG_START, mjpegPart } from '../server/live.ts';

const tick = () => new Promise((r) => setImmediate(r));

test('each MJPEG part is closed by the next boundary at once, so the browser shows the frame without waiting', () => {
  const jpeg = Buffer.from([0xff, 0xd8, 0x01, 0x02, 0xff, 0xd9]);
  const stream = Buffer.concat([MJPEG_START, mjpegPart(jpeg)]).toString('latin1');
  assert.equal(
    stream,
    '--d2dlivepage\r\nContent-Type: image/jpeg\r\nContent-Length: 6\r\n\r\n' + jpeg.toString('latin1') + '\r\n--d2dlivepage\r\n',
  );
});

test('queue listeners see a record job running, waiting on a Repair decision, running again, and done', async () => {
  const q = new Queue(new Bus());
  const states: string[] = [];
  q.onChange((job) => { if (job.kind === 'record') states.push(job.state); });
  const decision = Promise.withResolvers<void>();
  q.enqueue('record', 'p', 'demo', 'Record', async (ctx) => {
    ctx.waiting(true);
    await decision.promise;
    ctx.waiting(false);
  });
  await tick();
  decision.resolve();
  await tick();
  await tick();
  assert.deepEqual(states, ['queued', 'running', 'waiting', 'running', 'done']);
});
