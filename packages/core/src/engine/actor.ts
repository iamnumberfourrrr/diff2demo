// Performs Actions on the Target App. Paced (filming: gliding cursor, typing delay) or not (replaying unfilmed).
import { setTimeout as sleep } from 'node:timers/promises';
import type { Locator, Page } from 'playwright';
import type { Action, Box, ClickModifier, Point, WaitCondition } from '../plan/types.ts';
import type { Viewport } from './browser.ts';
import { locate } from './locate.ts';

export type TargetField = 'selector' | 'to';

export class ActionError extends Error {
  readonly kind: 'not-found' | 'failed';
  readonly field?: TargetField | 'waitFor';
  readonly selector?: string;
  constructor(kind: 'not-found' | 'failed', message: string, field?: TargetField | 'waitFor', selector?: string) {
    super(message);
    this.kind = kind;
    this.field = field;
    this.selector = selector;
  }
}

export interface ActorOptions {
  page: Page;
  viewport: Viewport;
  baseUrl: string;
  signal?: AbortSignal;
  /** Initial pacing; `Actor.paced` can change it later (replay unfilmed, then film on the same page). */
  paced: boolean;
  /** Called with every resolved target, e.g. to record its Fingerprint. */
  onTarget?: (action: Action, field: TargetField, loc: Locator, box: Box) => Promise<void>;
}

/** What a cut wait pauses: the Screencast filming the current Step. */
export interface Cutter {
  cut(): void;
  resume(): void;
}

/** Bottom band covered by the caption and top band, where a target is scrolled out of. */
const CAPTION_BAND = 110, TOP_BAND = 60;
const FIND_TIMEOUT = 6000;
const PASSIVE: Record<string, true> = { highlight: true, hover: true, scroll: true, wait: true, waitUntil: true };
const WAIT_TIMEOUT = 30;

export class Actor {
  readonly o: ActorOptions;
  mouse: { x: number; y: number };
  paced: boolean;
  /** Set while filming; cut waits pause it. */
  cutter: Cutter | null = null;
  /** Epoch ms at which the current Step's Narration ends (filming). */
  narrationEnds = 0;
  /** The last element pointed at in the current Step. */
  lastBox: Box | null = null;
  private captionText = '';
  constructor(o: ActorOptions) {
    this.o = o;
    this.mouse = { x: o.viewport.width / 2, y: o.viewport.height / 2 };
    this.paced = o.paced;
  }

  /** A Cancel-safe pause: the timers/promises sleep cannot be aborted mid-wait. */
  private rest(ms: number): Promise<void> {
    const s = this.o.signal;
    if (ms <= 0) return Promise.resolve();
    if (!s) return sleep(ms);
    if (s.aborted) return Promise.reject(new Error('Cancelled'));
    const { promise, resolve, reject } = Promise.withResolvers<void>();
    const onAbort = () => { clearTimeout(t); reject(new Error('Cancelled')); };
    const t = setTimeout(() => { s.removeEventListener('abort', onAbort); resolve(); }, ms);
    s.addEventListener('abort', onAbort, { once: true });
    return promise;
  }

  url(p: string): string { return new URL(p, this.o.baseUrl).toString(); }

  async caption(text: string): Promise<void> {
    this.captionText = text;
    await this.o.page.evaluate((t) => window.__d2d?.caption(t), text).catch(() => {});
  }

  async ring(box: Box | null): Promise<void> {
    await this.o.page.evaluate((b) => window.__d2d?.ring(b), box).catch(() => {});
  }

  async perform(a: Action): Promise<void> {
    this.o.signal?.throwIfAborted();
    const { page } = this.o;
    const paced = this.paced;
    switch (a.action) {
      case 'goto':
        await page.goto(this.url(a.path), { waitUntil: 'load', timeout: 30_000 })
          .catch((e: Error) => { throw new ActionError('failed', `goto ${a.path}: ${e.message.split('\n')[0]}`); });
        await this.quiet();
        await this.moveTo(this.mouse);
        if (this.captionText) await this.caption(this.captionText);
        return;
      case 'wait':
        if (a.seconds) await this.cutting(a.cut, () => this.rest(a.seconds! * 1000));
        if (a.until === 'narration' && paced) await this.rest(Math.max(0, this.narrationEnds - Date.now()));
        return;
      case 'waitUntil':
        await this.cutting(a.cut, () => this.waitUntil(a.until, a.value ?? '', (a.timeout ?? WAIT_TIMEOUT) * 1000));
        return;
    }
    if (a.action === 'scroll' && !a.selector) {
      await page.mouse.wheel(0, a.by ?? this.o.viewport.height * 0.6);
      await this.rest(paced ? 700 : 300);
      return;
    }
    if (a.action === 'press' && !a.selector) {
      await page.keyboard.press(a.key);
      await this.quiet();
      return;
    }

    const { loc, box } = await this.resolve(a, 'selector', a.selector!);
    const point = at(box, a.at);
    if (a.action !== 'drag') await this.ring(box);
    await this.glide(point);
    if (paced) await this.rest(250);
    try {
      switch (a.action) {
        case 'click': await this.click(point, a.modifiers, a.double); break;
        case 'fill':
          await this.click(point);
          await loc.fill('', { timeout: 3000 });
          await page.keyboard.type(a.value, { delay: paced ? 55 : 0 });
          break;
        case 'select': await loc.selectOption(a.value, { timeout: 3000 }); break;
        case 'press': await loc.press(a.key, { timeout: 3000 }); break;
        case 'drag': {
          await page.mouse.down();
          await this.rest(150);
          await this.glide({ x: point.x + 12, y: point.y + 12 }, 1);
          const dest = await this.resolve(a, 'to', a.to);
          await this.glide(at(dest.box, a.toAt), 0.5);
          if (paced) await this.rest(600);
          await page.mouse.up();
          break;
        }
      }
    } catch (e) {
      if (e instanceof ActionError) throw e;
      throw new ActionError('failed', `${a.action} ${a.selector}: ${(e as Error).message.split('\n')[0]}`, 'selector', a.selector);
    }
    if (a.waitFor) {
      await locate(page, a.waitFor).waitFor({ state: 'visible', timeout: FIND_TIMEOUT })
        .catch(() => { throw new ActionError('not-found', `waitFor ${a.waitFor}: never became visible`, 'waitFor', a.waitFor); });
    }
    if (!PASSIVE[a.action]) await this.quiet();
  }

  /** Visible element for a selector, scrolled clear of the caption band. */
  private async resolve(a: Action, field: TargetField, selector: string): Promise<{ loc: Locator; box: Box }> {
    const loc = locate(this.o.page, selector);
    const missing = () => new ActionError('not-found', `${a.action}: no visible element for ${selector}`, field, selector);
    try {
      await loc.waitFor({ state: 'visible', timeout: FIND_TIMEOUT });
    } catch {
      throw missing();
    }
    await loc.scrollIntoViewIfNeeded({ timeout: 3000 }).catch(() => {});
    let box = await loc.boundingBox();
    if (!box) throw missing();
    if (box.y < TOP_BAND || box.y + box.height > this.o.viewport.height - CAPTION_BAND) {
      await loc.evaluate((e) => e.scrollIntoView({ block: e.getBoundingClientRect().height > innerHeight * 0.6 ? 'start' : 'center', behavior: 'instant' }));
      await this.rest(this.o.paced ? 450 : 100);
      box = (await loc.boundingBox()) ?? box;
    }
    this.lastBox = box;
    await this.o.onTarget?.(a, field, loc, box);
    return { loc, box };
  }

  private async moveTo(p: { x: number; y: number }): Promise<void> {
    await this.o.page.mouse.move(p.x, p.y);
    await this.o.page.evaluate(([x, y]) => window.__d2d?.cursor(x, y), [p.x, p.y]).catch(() => {});
    this.mouse = p;
  }

  /** Eased movement so the cursor travels like a hand; one jump when not paced. */
  private async glide(to: { x: number; y: number }, speed = 1): Promise<void> {
    if (!this.o.paced) return this.moveTo(to);
    const from = this.mouse;
    const n = Math.max(10, Math.min(45, Math.round(Math.hypot(to.x - from.x, to.y - from.y) / (16 * speed))));
    for (let k = 1; k <= n; k++) {
      const t = k / n, e = t < 0.5 ? 2 * t * t : 1 - (-2 * t + 2) ** 2 / 2;
      await this.moveTo({ x: from.x + (to.x - from.x) * e, y: from.y + (to.y - from.y) * e });
      await this.rest(14);
    }
  }

  private async click(p: { x: number; y: number }, modifiers?: ClickModifier[], double = false): Promise<void> {
    await this.o.page.evaluate(([x, y]) => window.__d2d?.ripple(x, y), [p.x, p.y]).catch(() => {});
    for (const m of modifiers ?? []) await this.o.page.keyboard.down(m);
    try {
      // A double-click is two presses whose second carries clickCount 2, as a real mouse sends it (dblclick fires).
      for (let n = 1; n <= (double ? 2 : 1); n++) {
        await this.o.page.mouse.down({ clickCount: n });
        await this.rest(60);
        await this.o.page.mouse.up({ clickCount: n });
      }
    } finally {
      for (const m of [...(modifiers ?? [])].reverse()) await this.o.page.keyboard.up(m).catch(() => {});
    }
  }

  /** Runs `wait`, left out of the video when `cut` and filming. Wall time spent does not count against the Narration. */
  private async cutting(cut: boolean | undefined, wait: () => Promise<void>): Promise<void> {
    const c = cut && this.paced ? this.cutter : null;
    if (!c) return wait();
    const since = Date.now();
    c.cut();
    try {
      await wait();
    } finally {
      c.resume();
      this.narrationEnds += Date.now() - since;
    }
  }

  private async waitUntil(until: WaitCondition, value: string, timeout: number): Promise<void> {
    const { page } = this.o;
    const fail = (what: string) => () => {
      throw new ActionError('failed', `waitUntil ${until}${value ? ` ${value}` : ''}: ${what} within ${timeout / 1000}s`);
    };
    const s = this.o.signal;
    const race = <T>(p: Promise<T>): Promise<T> => (s ? Promise.race([p, abortOf(s)]) : p);
    switch (until) {
      case 'visible':
        await race(locate(page, value).waitFor({ state: 'visible', timeout })).catch(fail('never became visible'));
        break;
      case 'hidden':
        await race(locate(page, value).waitFor({ state: 'hidden', timeout })).catch(fail('was still visible'));
        break;
      case 'text':
        await race(page.getByText(value).first().waitFor({ state: 'visible', timeout })).catch(fail('the text never appeared'));
        break;
      case 'url':
        await race(page.waitForURL((u) => u.href.includes(value), { timeout })).catch(fail('the URL never matched'));
        break;
      case 'network-idle':
        await race(page.waitForLoadState('networkidle', { timeout })).catch(fail('requests were still in flight'));
        break;
    }
  }

  /** "Network idle" stand-in: no pending loads and no busy indicators, or their count steady for a second. */
  async quiet(): Promise<void> {
    const { page, signal } = this.o;
    const waitIdle = page.waitForLoadState('networkidle', { timeout: 3000 }).catch(() => {});
    if (signal) await Promise.race([waitIdle, abortOf(signal)]);
    else await waitIdle;
    let last = -1, steady = 0;
    for (let i = 0; i < 32; i++) {
      await this.rest(250);
      const busy = await page.evaluate(() => document.querySelectorAll('[aria-busy="true"],.MuiSkeleton-root,.MuiCircularProgress-root,.spinner,.loading').length).catch(() => 0);
      steady = busy === last ? steady + 1 : 0;
      last = busy;
      if (i >= 1 && (busy === 0 || steady >= 4)) return;
    }
  }
}


/** Rejects when `signal` aborts (Cancel); never resolves otherwise. */
function abortOf(signal: AbortSignal): Promise<never> {
  if (signal.aborted) return Promise.reject(new Error('Cancelled'));
  const { promise, reject } = Promise.withResolvers<never>();
  signal.addEventListener('abort', () => reject(new Error('Cancelled')), { once: true });
  return promise;
}

function at(b: Box, p: Point = [0.5, 0.5]): { x: number; y: number } {
  return { x: b.x + b.width * p[0], y: b.y + b.height * p[1] };
}
