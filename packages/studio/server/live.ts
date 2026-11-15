// The Live Page of each open Demo (ADR 0009): opened in the background, streamed as MJPEG to every viewer, frozen while
// a record job films the Demo, closed 10 minutes after its last viewer left. Routes return Actions; the UI writes them.
import type { ServerResponse } from 'node:http';
import {
  LiveBusy, authProfilePath, openLivePage, validatePlan,
  type LiveInput, type LivePage, type LiveTarget, type PickVerb,
} from '@diff2demo/core';
import type { DemoId, Job, LiveInstance, LivePageView, LiveState } from '../shared/api.ts';
import { HttpError, STREAMED, asBody, bool, int, num, readJson, route, str, type Route } from './http.ts';
import type { Bus, Queue } from './jobs.ts';
import { announce, effective, ensureApp, type Env } from './pipelines.ts';
import { demoDetail, findDemo, now, readMeta, readPlan, repoOf, requireConfig, writeMeta } from './store.ts';

const IDLE_MS = 10 * 60_000;
const BOUNDARY = 'd2dlivepage';
const VERBS: readonly PickVerb[] = ['click', 'fill', 'select', 'hover', 'highlight', 'drag'];

/** Opens a multipart/x-mixed-replace stream: the first boundary, which each part's trailing boundary then repeats. */
export const MJPEG_START = Buffer.from(`--${BOUNDARY}\r\n`);

/**
 * One JPEG part, closed by the next boundary right away, so a reader can tell the part is whole without waiting for
 * the next frame (the page sends frames only when it changes).
 */
export function mjpegPart(jpeg: Buffer): Buffer {
  return Buffer.concat([
    Buffer.from(`Content-Type: image/jpeg\r\nContent-Length: ${jpeg.length}\r\n\r\n`), jpeg, Buffer.from(`\r\n--${BOUNDARY}\r\n`),
  ]);
}

interface Entry {
  did: DemoId;
  state: LiveState;
  error?: string;
  url: string;
  viewport: { width: number; height: number };
  source: LivePageView['source'];
  page?: LivePage;
  /** The last Pick: what `act` works on. */
  target?: LiveTarget;
  last?: Buffer;
  clients: Set<ServerResponse>;
  /** Viewers whose socket is full: they skip frames until it drains. */
  full: Set<ServerResponse>;
  /** The newest frame a full viewer skipped, written once its socket drains. */
  waiting: Map<ServerResponse, Buffer>;
  idle?: NodeJS.Timeout;
  /** When the last viewer left (ms); the page closes IDLE_MS later. Unset while someone watches. */
  idleSince?: number;
}

export class LiveHub {
  private readonly entries = new Map<DemoId, Entry>();
  private readonly bus: Bus;
  private readonly env: Env;
  private readonly queue: Queue;

  constructor(bus: Bus, env: Env, queue: Queue) {
    this.bus = bus;
    this.env = env;
    this.queue = queue;
    queue.onChange((job) => this.jobChanged(job));
  }

  private view(e: Entry): LivePageView {
    return {
      demoId: e.did, state: e.state, url: e.url, viewport: e.viewport, streamUrl: `/api/live/${e.did}/stream`,
      teach: e.page?.teach ?? false, source: e.source, ...(e.error && { error: e.error }),
    };
  }

  private send(e: Entry): void {
    this.bus.send({ type: 'live', live: this.view(e) });
  }

  private filming(did: DemoId): boolean {
    return this.queue.list().some((j) => j.demoId === did && j.kind === 'record' && j.state === 'running');
  }

  /** A record job films the Demo: its Live Page stops streaming and refuses input until the job stops running. */
  private jobChanged(job: Job): void {
    if (job.kind !== 'record') return;
    const page = this.entries.get(job.demoId)?.page;
    if (page) void page.freeze(job.state === 'running').catch(() => {});
  }

  /** Opens the Demo's Live Page in the background, or returns the one already open. */
  open(did: DemoId): LivePageView {
    const known = this.entries.get(did);
    if (known && known.state !== 'closed' && known.state !== 'error') return this.view(known);
    const { pid, dir } = findDemo(did);
    const repo = repoOf(pid);
    const c = requireConfig(repo);
    const s = effective(c, dir);
    const startPath = readPlan(dir)?.startPath ?? '/';
    const e: Entry = {
      did, state: 'opening', url: new URL(startPath, c.url).href, viewport: s.session.viewport, source: s.browser.source,
      clients: known?.clients ?? new Set(), full: new Set(), waiting: new Map(),
    };
    this.entries.set(did, e);
    this.send(e);
    void (async () => {
      try {
        await ensureApp(this.env, repo, c, () => {});
        const page = await openLivePage({ browser: s.browser, session: s.session, baseUrl: c.url, startPath });
        if (this.entries.get(did) !== e) return void (await page.close());
        e.page = page;
        e.viewport = page.viewport;
        page.onChange(() => this.changed(e));
        page.onFrame((jpeg) => this.frame(e, jpeg));
        if (this.filming(did)) await page.freeze(true);
        this.changed(e);
        this.armIdle(e);
      } catch (err) {
        if (this.entries.get(did) !== e) return;
        e.state = 'error';
        e.error = (err as Error).message.split('\n')[0];
        this.send(e);
      }
    })();
    return this.view(e);
  }

  private changed(e: Entry): void {
    if (!e.page || this.entries.get(e.did) !== e) return;
    e.state = e.page.state;
    e.url = e.page.url();
    this.send(e);
    if (e.state === 'closed') this.forget(e);
  }

  private frame(e: Entry, jpeg: Buffer): void {
    e.last = jpeg;
    const part = mjpegPart(jpeg);
    for (const res of e.clients) this.deliver(e, res, part);
  }

  /**
   * Writes a frame to one viewer. A viewer whose socket is full skips frames, but keeps the newest one for when it
   * drains: the page sends frames only when it changes, so a dropped last frame would leave a stale picture.
   */
  private deliver(e: Entry, res: ServerResponse, part: Buffer): void {
    if (e.full.has(res)) {
      e.waiting.set(res, part);
      return;
    }
    if (res.write(part)) return;
    e.full.add(res);
    res.once('drain', () => {
      e.full.delete(res);
      const next = e.waiting.get(res);
      e.waiting.delete(res);
      if (next) this.deliver(e, res, next);
    });
  }

  private armIdle(e: Entry): void {
    clearTimeout(e.idle);
    if (e.clients.size) {
      e.idleSince = undefined;
      return;
    }
    e.idleSince = Date.now();
    e.idle = setTimeout(() => void this.close(e.did), IDLE_MS);
    e.idle.unref();
  }

  /** Every open Live Page, for the Live Pages menu. */
  list(): LiveInstance[] {
    return [...this.entries.values()]
      .filter((e) => e.state !== 'closed')
      .map((e) => ({
        ...this.view(e),
        viewers: e.clients.size,
        ...(e.idleSince !== undefined && !e.clients.size && { closesAt: new Date(e.idleSince + IDLE_MS).toISOString() }),
      }));
  }

  /** Streams the Demo's Live Page to one viewer until it disconnects. */
  stream(did: DemoId, res: ServerResponse): void {
    const e = this.entries.get(did);
    if (!e || e.state === 'closed' || e.state === 'error') throw new HttpError(404, 'The Live Page is not open');
    res.writeHead(200, { 'content-type': `multipart/x-mixed-replace; boundary=${BOUNDARY}`, 'cache-control': 'no-store', connection: 'keep-alive' });
    res.write(MJPEG_START);
    e.clients.add(res);
    clearTimeout(e.idle);
    e.idleSince = undefined;
    if (e.last) this.deliver(e, res, mjpegPart(e.last));
    res.on('close', () => {
      e.clients.delete(res);
      e.full.delete(res);
      e.waiting.delete(res);
      if (this.entries.get(did) === e) this.armIdle(e);
    });
  }

  /** The open, ready Live Page of a Demo. */
  page(did: DemoId): LivePage {
    const e = this.entries.get(did);
    if (!e?.page || e.state === 'closed') throw new HttpError(409, e?.state === 'opening' ? 'The Live Page is still opening' : 'The Live Page is not open');
    return e.page;
  }

  setTarget(did: DemoId, target: LiveTarget): void {
    const e = this.entries.get(did);
    if (e) e.target = target;
  }

  target(did: DemoId): LiveTarget {
    const t = this.entries.get(did)?.target;
    if (!t) throw new HttpError(409, 'Pick an element first');
    return t;
  }

  /** Accessibility snapshot of the open Live Page, for Draft Narration; undefined when none is open. */
  async snapshot(did: DemoId): Promise<string | undefined> {
    const page = this.entries.get(did)?.page;
    return page && page.state !== 'closed' ? page.snapshot().catch(() => undefined) : undefined;
  }

  private forget(e: Entry): void {
    clearTimeout(e.idle);
    for (const res of e.clients) res.end();
    e.clients.clear();
    if (this.entries.get(e.did) === e) this.entries.delete(e.did);
  }

  async close(did: DemoId): Promise<void> {
    const e = this.entries.get(did);
    if (!e) return;
    this.forget(e);
    e.state = 'closed';
    this.send(e);
    await e.page?.close().catch(() => {});
  }

  async closeAll(): Promise<void> {
    await Promise.all([...this.entries.keys()].map((did) => this.close(did)));
  }
}

/** LiveBusy is a 409; any other Live Page failure is the page's own problem (422), reported in one line. */
async function call<T>(fn: () => Promise<T>): Promise<T> {
  try {
    return await fn();
  } catch (e) {
    if (e instanceof HttpError) throw e;
    if (e instanceof LiveBusy) throw new HttpError(409, 'The Live Page is busy: filming or replaying');
    throw new HttpError(422, (e as Error).message.split('\n')[0]);
  }
}

const BUTTONS = ['left', 'middle', 'right'];

function point(b: Record<string, unknown>): { x: number; y: number } {
  return { x: num(b, 'x'), y: num(b, 'y') };
}

/** The `events` of an input request, checked one by one. */
function liveInputs(v: unknown): LiveInput[] {
  if (!Array.isArray(v) || v.length > 500) throw new HttpError(400, '"events" must be a list of at most 500 input events');
  return v.map((raw, i): LiveInput => {
    const b = asBody(raw);
    switch (b.type) {
      case 'move': return { type: 'move', ...point(b) };
      case 'wheel': return { type: 'wheel', ...point(b), dx: num(b, 'dx'), dy: num(b, 'dy') };
      case 'down': case 'up':
        if (!BUTTONS.includes(b.button as string)) throw new HttpError(400, `events[${i}]: "button" must be left, middle or right`);
        return { type: b.type, ...point(b), button: b.button as 'left' | 'middle' | 'right', clickCount: int(b, 'clickCount') };
      case 'key':
        if (b.phase !== 'down' && b.phase !== 'up') throw new HttpError(400, `events[${i}]: "phase" must be down or up`);
        return { type: 'key', phase: b.phase, key: str(b, 'key') };
      case 'text': return { type: 'text', text: str(b, 'text') };
      default: throw new HttpError(400, `events[${i}]: unknown input type ${JSON.stringify(b.type)}`);
    }
  });
}

export function liveRoutes(hub: LiveHub, env: Env): Route[] {
  const body = async (req: Parameters<typeof readJson>[0]) => asBody(await readJson(req));
  return [
    route('GET', '/api/live', async () => hub.list()),
    route('POST', '/api/live/:did', async ({ params }) => hub.open(params.did)),
    route('DELETE', '/api/live/:did', async ({ params }) => {
      await hub.close(params.did);
      return {};
    }),
    route('GET', '/api/live/:did/stream', async ({ params, res }) => {
      hub.stream(params.did, res);
      return STREAMED;
    }),
    route('POST', '/api/live/:did/input', async ({ params, req }) => {
      const events = liveInputs((await body(req)).events);
      return call(() => hub.page(params.did).input(events));
    }),
    route('POST', '/api/live/:did/choose', async ({ params, req }) => {
      const value = (await body(req)).value;
      if (typeof value !== 'string') throw new HttpError(400, '"value" must be a string');
      return call(() => hub.page(params.did).choose(value));
    }),
    route('POST', '/api/live/:did/navigate', async ({ params, req }) => {
      const to = str(await body(req), 'to').trim();
      return call(() => hub.page(params.did).navigate(to));
    }),
    route('POST', '/api/live/:did/teach', async ({ params, req }) => {
      const on = bool(await body(req), 'on');
      return call(() => hub.page(params.did).setTeach(on));
    }),
    route('POST', '/api/live/:did/copy', async ({ params }) => ({ text: await call(() => hub.page(params.did).copyText()) })),
    route('POST', '/api/live/:did/hover', async ({ params, req }) => {
      const p = point(await body(req));
      return call(() => hub.page(params.did).hover(p.x, p.y));
    }),
    route('POST', '/api/live/:did/pick', async ({ params, req }) => {
      const p = point(await body(req));
      const target = await call(() => hub.page(params.did).pick(p.x, p.y));
      hub.setTarget(params.did, target);
      return target;
    }),
    route('POST', '/api/live/:did/act', async ({ params, req }) => {
      const b = await body(req);
      const verb = b.verb as PickVerb;
      if (!VERBS.includes(verb)) throw new HttpError(400, `"verb" must be one of ${VERBS.join(', ')}`);
      if (b.value !== undefined && typeof b.value !== 'string') throw new HttpError(400, '"value" must be a string');
      const target = hub.target(params.did);
      const page = hub.page(params.did);
      const to = b.to === undefined ? undefined : point(asBody(b.to));
      const action = await call(async () => {
        const drop = to && (await page.pick(to.x, to.y));
        return page.act(target, verb, { value: b.value as string | undefined, to: drop });
      });
      return { action, url: page.url() };
    }),
    route('POST', '/api/live/:did/replay', async ({ params, req }) => {
      const b = await body(req);
      let plan;
      try {
        plan = validatePlan(b.plan, { draft: true });
      } catch (e) {
        throw new HttpError(400, (e as Error).message.split('\n')[0]);
      }
      const step = int(b, 'step');
      const action = int(b, 'action');
      if (step < -1 || step >= plan.steps.length || action < 0) throw new HttpError(400, 'No such Step or Action in the Plan');
      await call(() => hub.page(params.did).replay(plan, step, action));
      return hub.open(params.did);
    }),
    route('POST', '/api/live/:did/auth-profile', async ({ params, req }) => {
      const name = str(await body(req), 'name').trim();
      try {
        authProfilePath(name);
      } catch (e) {
        throw new HttpError(400, (e as Error).message);
      }
      await call(() => hub.page(params.did).saveAuthProfile(name));
      const { pid, dir } = findDemo(params.did);
      const meta = readMeta(dir);
      meta.authProfile = name;
      meta.updatedAt = now();
      writeMeta(dir, meta);
      announce(env, pid, repoOf(pid), dir);
      return demoDetail(pid, dir);
    }),
  ];
}
