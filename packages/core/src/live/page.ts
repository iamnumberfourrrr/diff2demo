// The Live Page (ADR 0009): the Target App opened by the engine's own browser source, streamed as JPEG frames and
// driven by the author's forwarded input. Picks resolve elements to selectors + Fingerprints; Teach turns what the
// author does into Actions. It never writes the Plan: callers append the Actions it returns.
import type { CDPSession, Page } from 'playwright';
import { Actor } from '../engine/actor.ts';
import { openSession, type BrowserConfig, type BrowserSourceId, type Session, type SessionOptions, type Viewport } from '../engine/browser.ts';
import { locateAll, observe } from '../engine/locate.ts';
import { actionsBefore } from '../plan/before.ts';
import type { Action, Plan } from '../plan/types.ts';
import { authProfilePath } from '../user.ts';
import { focusedTarget, hoverTarget, pickTarget } from './target.ts';
import { NetworkWatch, Teacher } from './teach.ts';
import type { LiveInput, LiveResult, LiveState, LiveTarget, PickVerb } from './types.ts';

/** The Live Page is filming-frozen, replaying, or closed: the request was not performed. */
export class LiveBusy extends Error {}

export interface LiveOptions {
  browser: BrowserConfig;
  session: SessionOptions;
  baseUrl: string;
  /** Plan.startPath: where the Live Page opens. */
  startPath: string;
}

export interface LivePage {
  readonly viewport: Viewport;
  readonly source: BrowserSourceId;
  readonly state: LiveState;
  readonly teach: boolean;
  url(): string;
  /** JPEG frames of the page; the latest one is delivered at once. Returns unsubscribe. */
  onFrame(cb: (jpeg: Buffer) => void): () => void;
  /** URL, state or Teach changed, or the page closed by itself. Returns unsubscribe. */
  onChange(cb: () => void): () => void;
  input(events: LiveInput[]): Promise<LiveResult>;
  choose(value: string): Promise<LiveResult>;
  /** A path, an absolute URL, or 'back' | 'forward' | 'reload'. */
  navigate(to: string): Promise<LiveResult>;
  setTeach(on: boolean): Promise<LiveResult>;
  hover(x: number, y: number): Promise<LiveTarget | null>;
  pick(x: number, y: number): Promise<LiveTarget>;
  /** The text the author selected on the page, '' when none. */
  copyText(): Promise<string>;
  /** Performs the verb unfilmed on `target` and returns the Action, with its Fingerprint. */
  act(target: LiveTarget, verb: PickVerb, o?: { value?: string; to?: LiveTarget }): Promise<Action>;
  /** Replays startPath, Setup and every Action before Action `action` of Step `step` (-1 = Setup). */
  replay(plan: Plan, step: number, action: number): Promise<void>;
  snapshot(): Promise<string>;
  saveAuthProfile(name: string): Promise<void>;
  freeze(on: boolean): Promise<void>;
  close(): Promise<void>;
}

/** Where each Action of `actionsBefore` sits, for error messages. */
function positionsBefore(plan: Plan, step: number, action: number): string[] {
  const setup = (plan.setup ?? []).slice(0, step < 0 ? action : undefined).map((_, j) => `Setup, Action ${j + 1}`);
  if (step < 0) return setup;
  const steps = plan.steps.slice(0, step + 1).flatMap((s, i) =>
    (i === step ? s.actions.slice(0, action) : s.actions).map((_, j) => `Step ${i + 1}, Action ${j + 1}`));
  return [...setup, ...steps];
}

/** Frames up to this many device px per CSS px: sharp enough to read, light enough to stream. */
const MAX_FRAME_SCALE = 1.5;
/** A press and release further apart than this is a drag (taught as one when it lands on another element). */
const CLICK_SLOP = 5;

export async function openLivePage(o: LiveOptions): Promise<LivePage> {
  const session = await openSession(o.browser, o.session);
  try {
    await session.page.goto(new URL(o.startPath, o.baseUrl).toString(), { waitUntil: 'load', timeout: 30_000 });
  } catch (e) {
    await session.close();
    throw new Error(`Cannot open ${o.startPath}: ${(e as Error).message.split('\n')[0]}`);
  }
  const live = new Live(session, o);
  await live.start();
  return live;
}

class Live implements LivePage {
  state: LiveState = 'live';
  teach = false;
  readonly viewport: Viewport;
  readonly source: BrowserSourceId;
  private readonly session: Session;
  private readonly page: Page;
  private readonly baseUrl: string;
  private readonly teacher: Teacher;
  private readonly frames = new Set<(jpeg: Buffer) => void>();
  private readonly changes = new Set<() => void>();
  private last: Buffer | null = null;
  private cdp: CDPSession | null = null;
  private chain: Promise<unknown> = Promise.resolve();
  /** A native <select> the author pressed, waiting for choose(). */
  private choosing: LiveTarget | null = null;
  private choose_: LiveResult['choose'];
  /** The press of a <select> was not sent to the page, so neither is its release. */
  private swallowUp = false;
  private down: { x: number; y: number; target: LiveTarget | null } | null = null;

  constructor(session: Session, o: LiveOptions) {
    this.session = session;
    this.page = session.page;
    this.viewport = session.viewport;
    this.source = o.browser.source;
    this.baseUrl = o.baseUrl;
    this.teacher = new Teacher(this.page, new NetworkWatch(this.page));
  }

  async start(): Promise<void> {
    const { page } = this;
    page.on('framenavigated', (f) => { if (f === page.mainFrame()) this.changed(); });
    page.on('close', () => {
      if (this.state === 'closed') return;
      this.state = 'closed';
      this.changed();
    });
    // One page, as filming: a link that opens a tab or window opens here instead.
    page.on('popup', (popup) => void (async () => {
      await popup.waitForURL((u) => u.href !== 'about:blank', { timeout: 5000 }).catch(() => {});
      const url = popup.url();
      await popup.close().catch(() => {});
      if (url !== 'about:blank') await this.run(() => page.goto(url, { waitUntil: 'load', timeout: 30_000 })).catch(() => {});
    })());
    this.cdp = await page.context().newCDPSession(page);
    this.cdp.on('Page.screencastFrame', (f) => {
      this.cdp?.send('Page.screencastFrameAck', { sessionId: f.sessionId }).catch(() => {});
      const jpeg = Buffer.from(f.data, 'base64');
      this.last = jpeg;
      for (const cb of this.frames) cb(jpeg);
    });
    await this.stream(true);
  }

  private async stream(on: boolean): Promise<void> {
    if (!this.cdp) return;
    if (!on) {
      await this.cdp.send('Page.stopScreencast').catch(() => {});
      return;
    }
    const scale = Math.min(this.session.dpr, MAX_FRAME_SCALE);
    await this.cdp.send('Page.startScreencast', {
      format: 'jpeg', quality: 70, everyNthFrame: 1,
      maxWidth: Math.round(this.viewport.width * scale), maxHeight: Math.round(this.viewport.height * scale),
    });
  }

  private changed(): void {
    for (const cb of this.changes) cb();
  }

  /** Runs `fn` after every earlier request, so forwarded input keeps its order. Refuses while not live. */
  private run<T>(fn: () => Promise<T>, anyState = false): Promise<T> {
    const busy = () => new LiveBusy(`The Live Page is ${this.state}`);
    if (!anyState && this.state !== 'live') return Promise.reject(busy());
    const next = this.chain.then(() => {
      if (!anyState && this.state !== 'live') throw busy();
      return fn();
    });
    this.chain = next.catch(() => {});
    return next;
  }

  private result(): LiveResult {
    const choose = this.choose_;
    this.choose_ = undefined;
    return { url: this.page.url(), taught: this.teacher.take(), ...(choose && { choose }) };
  }

  url(): string {
    return this.page.url();
  }

  onFrame(cb: (jpeg: Buffer) => void): () => void {
    this.frames.add(cb);
    if (this.last) cb(this.last);
    return () => this.frames.delete(cb);
  }

  onChange(cb: () => void): () => void {
    this.changes.add(cb);
    return () => this.changes.delete(cb);
  }

  input(events: LiveInput[]): Promise<LiveResult> {
    return this.run(async () => {
      for (const e of events) await this.apply(e);
      return this.result();
    });
  }

  private async apply(e: LiveInput): Promise<void> {
    const { page, teacher } = this;
    switch (e.type) {
      case 'move':
        await page.mouse.move(e.x, e.y);
        return;
      case 'wheel':
        await page.mouse.move(e.x, e.y);
        if (this.teach) {
          await teacher.flush();
          teacher.scroll(e.dy);
        }
        await page.mouse.wheel(e.dx, e.dy);
        return;
      case 'text':
        await this.typingStarts();
        await page.keyboard.insertText(e.text);
        return;
      case 'down':
        if (e.button === 'left' && (await this.pressSelect(e.x, e.y))) return;
        if (this.teach && e.button === 'left') {
          const target = await pickTarget(page, e.x, e.y).catch(() => null);
          if (target?.kind === 'text') await teacher.focus(target);
          else await teacher.flush();
          this.down = { x: e.x, y: e.y, target };
        }
        await page.mouse.move(e.x, e.y);
        await page.mouse.down({ button: e.button, clickCount: e.clickCount });
        return;
      case 'up': {
        if (this.swallowUp) {
          this.swallowUp = false;
          return;
        }
        const d = this.down;
        this.down = null;
        const still = d && Math.hypot(e.x - d.x, e.y - d.y) <= CLICK_SLOP;
        // Where a drag lands, read before the release can move or remove the dragged element.
        const dropped = this.teach && e.button === 'left' && d && !still && d.target?.kind === 'other'
          ? await this.dropTarget(d.target, e.x, e.y)
          : null;
        await page.mouse.move(e.x, e.y);
        await page.mouse.up({ button: e.button, clickCount: e.clickCount });
        if (!this.teach || e.button !== 'left' || d?.target?.kind !== 'other') return;
        if (still && e.clickCount === 1) teacher.click(d.target);
        else if (still && e.clickCount === 2) teacher.doubleClick(d.target);
        else if (dropped && !(await this.selectedText())) teacher.drag(d.target, dropped);
        return;
      }
      case 'key':
        if (e.phase === 'up') {
          teacher.keyUp(e.key);
          await page.keyboard.up(e.key).catch(() => {});
          return;
        }
        {
          const combo = teacher.keyDown(e.key);
          if (!combo && e.key.length === 1) await this.typingStarts();
          const field = teacher.pendingTarget;
          // Read the field before the key can submit or leave it.
          if (this.teach && combo) await teacher.flush();
          await page.keyboard.down(e.key).catch(() => {}); // keys the page cannot type (IME "Process", "Dead") are dropped
          if (this.teach && combo) teacher.press(combo, field?.selector, field);
        }
        return;
    }
  }

  /** Typing into a field reached by keyboard (Tab, a shortcut that focuses a search box) is taught like a clicked one. */
  private async typingStarts(): Promise<void> {
    if (!this.teach || this.teacher.pendingTarget) return;
    const target = await focusedTarget(this.page);
    if (target?.kind === 'text') await this.teacher.focus(target);
  }

  /** The element under the pointer at a drag's release, looking past the dragged element; null when it is the same. */
  private async dropTarget(from: LiveTarget, x: number, y: number): Promise<LiveTarget | null> {
    const dragged = await locateAll(this.page, from.selector).first().elementHandle({ timeout: 500 }).catch(() => null);
    const to = await pickTarget(this.page, x, y, dragged ?? undefined).catch(() => null);
    await dragged?.dispose();
    return to && to.selector !== from.selector ? to : null;
  }

  /** Whether the author's press-and-move selected text (a selection, not a drag to teach). */
  private selectedText(): Promise<boolean> {
    return this.page.evaluate(() => (getSelection()?.toString() ?? '').trim() !== '').catch(() => false);
  }

  /** The text the author selected: a field's selection or the page's, in whichever frame has one. */
  copyText(): Promise<string> {
    return this.run(async () => {
      for (const f of this.page.frames()) {
        const text = await f.evaluate(() => {
          const a = document.activeElement;
          // Chrome's getSelection() does not include text selected inside an input or textarea.
          if ((a instanceof HTMLInputElement || a instanceof HTMLTextAreaElement) && a.selectionStart !== null && a.selectionEnd !== null) {
            return a.value.slice(a.selectionStart, a.selectionEnd);
          }
          return getSelection()?.toString() ?? '';
        }).catch(() => '');
        if (text) return text;
      }
      return '';
    });
  }

  /** A native <select>'s popup is not part of the page's frames: ask the Studio to show its options instead. */
  private async pressSelect(x: number, y: number): Promise<boolean> {
    const probe = await hoverTarget(this.page, x, y);
    if (probe?.kind !== 'select') return false;
    const target = await pickTarget(this.page, x, y).catch(() => null);
    if (!target) return false;
    if (this.teach) await this.teacher.flush();
    this.choosing = target;
    this.choose_ = { box: target.box, options: target.options ?? [] };
    this.swallowUp = true;
    return true;
  }

  choose(value: string): Promise<LiveResult> {
    return this.run(async () => {
      const target = this.choosing;
      if (!target) throw new Error('No dropdown is waiting for a choice');
      this.choosing = null;
      await locateAll(this.page, target.selector).first().selectOption(value, { timeout: 3000 });
      if (this.teach) this.teacher.select(target, value);
      return this.result();
    });
  }

  /** Where Teach sends `goto`: a path when the page is on the Target App's origin, else the whole URL. */
  private gotoPath(url: string): string {
    const u = new URL(url);
    return u.origin === new URL(this.baseUrl).origin ? u.pathname + u.search + u.hash : u.href;
  }

  navigate(to: string): Promise<LiveResult> {
    return this.run(async () => {
      const { page } = this;
      if (this.teach) await this.teacher.flush();
      const opts = { waitUntil: 'load' as const, timeout: 30_000 };
      try {
        if (to === 'back') await page.goBack(opts);
        else if (to === 'forward') await page.goForward(opts);
        else if (to === 'reload') await page.reload(opts);
        else await page.goto(/^[a-z][\w+.-]*:/i.test(to) ? to : new URL(to, this.baseUrl).toString(), opts);
      } catch (e) {
        throw new Error(`Cannot open ${to}: ${(e as Error).message.split('\n')[0]}`);
      }
      if (this.teach && to !== 'reload') this.teacher.goto(this.gotoPath(page.url()));
      return this.result();
    });
  }

  setTeach(on: boolean): Promise<LiveResult> {
    return this.run(async () => {
      if (this.teach && !on) await this.teacher.flush();
      const out = this.result();
      this.teacher.reset();
      this.teach = on;
      this.changed();
      return out;
    });
  }

  hover(x: number, y: number): Promise<LiveTarget | null> {
    return this.run(() => hoverTarget(this.page, x, y));
  }

  pick(x: number, y: number): Promise<LiveTarget> {
    return this.run(() => pickTarget(this.page, x, y));
  }

  act(target: LiveTarget, verb: PickVerb, o: { value?: string; to?: LiveTarget } = {}): Promise<Action> {
    return this.run(async () => {
      const t = { selector: target.selector, fingerprint: target.fingerprint };
      let a: Action;
      switch (verb) {
        case 'fill': a = { action: 'fill', ...t, value: o.value ?? '' }; break;
        case 'select':
          if (o.value === undefined) throw new Error('Choose an option first');
          a = { action: 'select', ...t, value: o.value };
          break;
        case 'drag':
          if (!o.to) throw new Error('Pick where to drop it first');
          a = { action: 'drag', ...t, to: o.to.selector, toFingerprint: o.to.fingerprint };
          break;
        default: a = { action: verb, ...t };
      }
      await new Actor({ page: this.page, viewport: this.viewport, baseUrl: this.baseUrl, paced: false }).perform(a);
      return a;
    });
  }

  replay(plan: Plan, step: number, action: number): Promise<void> {
    return this.run(async () => {
      this.state = 'replaying';
      this.changed();
      this.teacher.reset();
      this.choosing = null;
      const actor = new Actor({ page: this.page, viewport: this.viewport, baseUrl: this.baseUrl, paced: false });
      const where = positionsBefore(plan, step, action);
      let at = 'the start path';
      try {
        await actor.perform({ action: 'goto', path: plan.startPath });
        for (const [i, a] of actionsBefore(plan, step, action).entries()) {
          at = where[i] ?? `Action ${i + 1}`;
          await actor.perform(a);
        }
      } catch (e) {
        throw new Error(`Replay stopped at ${at}: ${(e as Error).message.split('\n')[0]}`);
      } finally {
        if (this.state === 'replaying') this.state = 'live';
        this.changed();
      }
    });
  }

  snapshot(): Promise<string> {
    return this.run(() => observe(this.page), true);
  }

  saveAuthProfile(name: string): Promise<void> {
    if (this.source === 'attach') {
      return Promise.reject(new Error('The Live Page is a tab in your own Chrome, which keeps its own sign-in; there is nothing to save'));
    }
    const file = authProfilePath(name);
    return this.run(async () => { await this.page.context().storageState({ path: file }); }, true);
  }

  freeze(on: boolean): Promise<void> {
    return this.run(async () => {
      if (this.state === 'closed') return;
      if (on === (this.state === 'frozen')) return;
      await this.stream(!on);
      this.state = on ? 'frozen' : 'live';
      this.changed();
    }, true);
  }

  async close(): Promise<void> {
    if (this.state === 'closed') return;
    this.state = 'closed';
    this.frames.clear();
    await this.cdp?.detach().catch(() => {});
    await this.session.close();
    this.changed();
    this.changes.clear();
  }
}
