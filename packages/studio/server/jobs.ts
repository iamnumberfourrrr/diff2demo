// One serial queue for heavy work (plan, record, render, voice) and the SSE bus that reports it.
import { randomUUID } from 'node:crypto';
import type { ServerResponse } from 'node:http';
import type { DemoId, Job, JobKind, ProjectId, ServerEvent } from '../shared/api.ts';
import { HttpError } from './http.ts';
import { now } from './store.ts';

export class Bus {
  private readonly clients = new Set<ServerResponse>();

  attach(res: ServerResponse): void {
    res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-store', connection: 'keep-alive' });
    res.write(': connected\n\n');
    this.clients.add(res);
    const ping = setInterval(() => res.write(': ping\n\n'), 25_000);
    res.on('close', () => { clearInterval(ping); this.clients.delete(res); });
  }

  send(ev: ServerEvent): void {
    const data = `data: ${JSON.stringify(ev)}\n\n`;
    for (const c of this.clients) c.write(data);
  }

  close(): void {
    for (const c of this.clients) c.end();
    this.clients.clear();
  }
}

export class Cancelled extends Error {
  constructor() { super('Cancelled'); }
}

export interface JobContext {
  job: Job;
  signal: AbortSignal;
  log(line: string): void;
  progress(done: number, total: number, message?: string): void;
  /** Marks the job as waiting on the author (e.g. a Repair decision) or running again. */
  waiting(on: boolean, message?: string): void;
  /** Throws Cancelled when the job was cancelled. */
  check(): void;
}

type Runner = (ctx: JobContext) => Promise<void>;

const LOG_TAIL = 200;
const KEEP_FINISHED = 50;

export class Queue {
  private readonly jobs: Job[] = [];
  private readonly runners = new Map<string, Runner>();
  private readonly aborts = new Map<string, AbortController>();
  private readonly listeners = new Set<(job: Job) => void>();
  private readonly bus: Bus;

  constructor(bus: Bus) {
    this.bus = bus;
  }

  /** Called with a job each time its state or progress changes. */
  onChange(cb: (job: Job) => void): void {
    this.listeners.add(cb);
  }

  list(): Job[] {
    return [...this.jobs].reverse();
  }

  /** True while a job for this demo is queued, running or waiting. */
  busy(demoId: DemoId): boolean {
    return this.jobs.some((j) => j.demoId === demoId && (j.state === 'queued' || j.state === 'running' || j.state === 'waiting'));
  }

  enqueue(kind: JobKind, projectId: ProjectId, demoId: DemoId, label: string, run: Runner): Job {
    if (this.busy(demoId)) throw new HttpError(409, 'This Demo already has a job queued or running');
    const job: Job = { id: randomUUID().slice(0, 8), kind, projectId, demoId, label, state: 'queued', createdAt: now(), log: [] };
    this.jobs.push(job);
    this.runners.set(job.id, run);
    this.trim();
    this.emit(job);
    this.pump();
    return job;
  }

  cancel(id: string): Job {
    const job = this.jobs.find((j) => j.id === id);
    if (!job) throw new HttpError(404, `No job ${id}`);
    if (job.state === 'queued') {
      this.finish(job, 'cancelled');
      this.runners.delete(id);
    } else if (job.state === 'running' || job.state === 'waiting') {
      this.aborts.get(id)?.abort();
    }
    return job;
  }

  private emit(job: Job): void {
    this.bus.send({ type: 'job', job });
    for (const cb of this.listeners) cb(job);
  }

  private finish(job: Job, state: Job['state'], error?: string): void {
    job.state = state;
    job.finishedAt = now();
    if (error) job.error = error;
    this.emit(job);
  }

  private trim(): void {
    const done = this.jobs.filter((j) => j.state === 'done' || j.state === 'failed' || j.state === 'cancelled');
    for (const j of done.slice(0, Math.max(0, done.length - KEEP_FINISHED))) this.jobs.splice(this.jobs.indexOf(j), 1);
  }

  /** At most one job runs at a time; a job waiting on the author does not hold the slot. */
  private pump(): void {
    while (!this.jobs.some((j) => j.state === 'running')) {
      const job = this.jobs.find((j) => j.state === 'queued');
      if (!job) return;
      void this.runOne(job); // marks the job running before its first await
    }
  }

  private async runOne(job: Job): Promise<void> {
    const run = this.runners.get(job.id)!;
    const ctl = new AbortController();
    this.aborts.set(job.id, ctl);
    job.state = 'running';
    job.startedAt = now();
    this.emit(job);
    const ctx: JobContext = {
      job,
      signal: ctl.signal,
      log: (line) => {
        job.log.push(line);
        if (job.log.length > LOG_TAIL) job.log.splice(0, job.log.length - LOG_TAIL);
        this.bus.send({ type: 'log', jobId: job.id, line });
      },
      progress: (done, total, message) => {
        job.progress = { done, total, message };
        this.emit(job);
      },
      waiting: (on, message) => {
        job.state = on ? 'waiting' : 'running';
        if (message) job.progress = { ...(job.progress ?? { done: 0, total: 0 }), message };
        this.emit(job);
        if (on) this.pump();
      },
      check: () => {
        if (ctl.signal.aborted) throw new Cancelled();
      },
    };
    try {
      await run(ctx);
      this.finish(job, ctl.signal.aborted ? 'cancelled' : 'done');
    } catch (e) {
      if (e instanceof Cancelled || ctl.signal.aborted) this.finish(job, 'cancelled');
      else this.finish(job, 'failed', (e as Error).message);
    } finally {
      this.runners.delete(job.id);
      this.aborts.delete(job.id);
      this.pump();
    }
  }
}
