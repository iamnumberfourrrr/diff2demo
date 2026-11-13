import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Bus, Queue } from '../server/jobs.ts';

const tick = () => new Promise((r) => setImmediate(r));

test('one job runs at a time; a job waiting on the author yields its slot', async () => {
  const q = new Queue(new Bus());
  const releaseA = Promise.withResolvers<void>();
  const decision = Promise.withResolvers<void>();
  const order: string[] = [];

  const a = q.enqueue('rehearse', 'p', 'demo-a', 'A', async (ctx) => {
    order.push('a:start');
    ctx.waiting(true, 'Waiting for your Repair decision');
    await decision.promise;
    ctx.waiting(false);
    order.push('a:end');
  });
  const b = q.enqueue('render', 'p', 'demo-b', 'B', async () => {
    order.push('b:start');
    await releaseA.promise;
    order.push('b:end');
  });
  const c = q.enqueue('render', 'p', 'demo-c', 'C', async () => { order.push('c:start'); });
  await tick();

  assert.equal(a.state, 'waiting');
  assert.equal(b.state, 'running', 'B starts while A waits on the author');
  assert.equal(c.state, 'queued', 'C stays queued: only one job is active');

  releaseA.resolve();
  await tick(); await tick();
  assert.deepEqual([b.state, c.state], ['done', 'done']);

  decision.resolve();
  await tick(); await tick();
  assert.equal(a.state, 'done');
  assert.deepEqual(order, ['a:start', 'b:start', 'b:end', 'c:start', 'a:end']);
});

test('cancelling a waiting job aborts its signal', async () => {
  const q = new Queue(new Bus());
  const job = q.enqueue('rehearse', 'p', 'demo', 'R', async (ctx) => {
    ctx.waiting(true);
    const aborted = Promise.withResolvers<void>();
    ctx.signal.addEventListener('abort', () => aborted.resolve(), { once: true });
    await aborted.promise;
    ctx.check();
  });
  await tick();
  assert.equal(job.state, 'waiting');
  q.cancel(job.id);
  await tick(); await tick();
  assert.equal(job.state, 'cancelled');
});

test('a Demo cannot queue a second job while one is pending', () => {
  const q = new Queue(new Bus());
  q.enqueue('render', 'p', 'demo', 'R', () => new Promise(() => {}));
  assert.throws(() => q.enqueue('rehearse', 'p', 'demo', 'R2', async () => {}), /already has a job/);
});
