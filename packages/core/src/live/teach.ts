// Teach: turns what the author does by hand on the Live Page into Actions (GLOSSARY: Teach).
// Clicks become click (a double-click marks it double), typing in a field becomes one fill with its final value, a
// native <select> choice becomes select, Enter/Escape/Tab and modifier shortcuts become press, address-bar navigation
// becomes goto, wheel turns become a page scroll, pressing on an element and letting go over another becomes drag.
// When the page was still busy well after the previous taught Action, the next element Action waits until it is
// visible first. Actions that continue the previous one (the second press, more wheel) merge via plan/taught.ts.
import type { Page } from 'playwright';
import type { Action, ClickModifier } from '../plan/types.ts';
import { fieldValue } from './target.ts';
import type { LiveTarget } from './types.ts';

/** Network activity longer than this after a taught Action means the next element may appear late. */
const SLOW_MS = 1500;
/** Activity this long after an Action is no longer attributed to it (polling, analytics). */
const ATTRIBUTE_MS = 10_000;
const PRESSED_KEYS: Record<string, true> = { Enter: true, Escape: true, Tab: true };
const MODIFIERS: Record<string, ClickModifier> = { Shift: 'Shift', Control: 'Control', Alt: 'Alt', Meta: 'Meta' };

/** In-flight requests of a page, and when they last all finished. */
export class NetworkWatch {
  private inflight = 0;
  private settledAt = 0;
  constructor(page: Page) {
    const start = () => { this.inflight += 1; };
    const end = () => {
      this.inflight = Math.max(0, this.inflight - 1);
      if (this.inflight === 0) this.settledAt = Date.now();
    };
    page.on('request', start);
    page.on('requestfinished', end);
    page.on('requestfailed', end);
  }

  /** Whether requests kept running for longer than SLOW_MS after `since`. */
  slowSince(since: number): boolean {
    const now = Date.now();
    const busyUntil = this.inflight > 0 ? now : this.settledAt;
    return Math.min(busyUntil, since + ATTRIBUTE_MS) - since > SLOW_MS;
  }
}

export class Teacher {
  on = false;
  /** Modifier keys the author holds right now. */
  readonly held = new Set<ClickModifier>();
  private pending: { target: LiveTarget; initial: string } | null = null;
  private lastAt = 0;
  private readonly out: Action[] = [];
  private readonly page: Page;
  private readonly net: NetworkWatch;

  constructor(page: Page, net: NetworkWatch) {
    this.page = page;
    this.net = net;
  }

  /** Taught Actions since the last call. */
  take(): Action[] {
    return this.out.splice(0);
  }

  reset(): void {
    this.pending = null;
    this.lastAt = 0;
    this.out.length = 0;
  }

  /** The field being typed into, whose fill is taught when the author leaves it. */
  get pendingTarget(): LiveTarget | undefined {
    return this.pending?.target;
  }

  private emit(a: Action): void {
    const selector = 'selector' in a ? a.selector : undefined;
    if (selector && a.action !== 'press' && this.lastAt && this.net.slowSince(this.lastAt)) {
      this.out.push({ action: 'waitUntil', until: 'visible', value: selector });
    }
    this.out.push(a);
    this.lastAt = Date.now();
  }

  /** A field the author clicked into: its final value is taught as one fill when they leave it. */
  async focus(target: LiveTarget): Promise<void> {
    if (this.pending?.target.selector === target.selector) return;
    await this.flush();
    const initial = await fieldValue(this.page, target.selector).catch(() => '');
    this.pending = { target, initial };
  }

  /** Teaches the pending field's fill when its value changed. Read before anything that may remove the field. */
  async flush(): Promise<void> {
    const p = this.pending;
    if (!p) return;
    this.pending = null;
    const value = await fieldValue(this.page, p.target.selector).catch(() => null);
    if (value === null || value === p.initial) return;
    this.emit({ action: 'fill', selector: p.target.selector, value, fingerprint: p.target.fingerprint });
  }

  click(target: LiveTarget): void {
    const modifiers = [...this.held];
    this.emit({ action: 'click', selector: target.selector, fingerprint: target.fingerprint, ...(modifiers.length && { modifiers }) });
  }

  /** The second press of a double-click on the element whose click was just taught: merges into that click. */
  doubleClick(target: LiveTarget): void {
    // Not through emit: a wait between the two presses would keep them from merging, and they are one gesture.
    const modifiers = [...this.held];
    this.out.push({ action: 'click', selector: target.selector, fingerprint: target.fingerprint, double: true, ...(modifiers.length && { modifiers }) });
    this.lastAt = Date.now();
  }

  /** Vertical wheel turns of the page, in CSS px (negative: up). Horizontal scrolling is not taught. */
  scroll(dy: number): void {
    const by = Math.round(dy);
    if (by) this.emit({ action: 'scroll', by });
  }

  drag(from: LiveTarget, to: LiveTarget): void {
    this.emit({ action: 'drag', selector: from.selector, fingerprint: from.fingerprint, to: to.selector, toFingerprint: to.fingerprint });
  }

  select(target: LiveTarget, value: string): void {
    this.emit({ action: 'select', selector: target.selector, value, fingerprint: target.fingerprint });
  }

  goto(path: string): void {
    this.emit({ action: 'goto', path });
  }

  /** Tracks modifiers; returns the Playwright key combo to teach for this key-down, if it is one Teach records. */
  keyDown(key: string): string | undefined {
    const mod = MODIFIERS[key];
    if (mod) {
      this.held.add(mod);
      return undefined;
    }
    const chord = [...this.held].filter((m) => m !== 'Shift');
    if (!PRESSED_KEYS[key] && !chord.length) return undefined;
    return [...this.held, key].join('+');
  }

  keyUp(key: string): void {
    const mod = MODIFIERS[key];
    if (mod) this.held.delete(mod);
  }

  /** Teaches a key press, inside the field it was pressed in when there was one. */
  press(combo: string, selector: string | undefined, target: LiveTarget | undefined): void {
    this.emit(selector
      ? { action: 'press', key: combo, selector, ...(target && { fingerprint: target.fingerprint }) }
      : { action: 'press', key: combo });
  }
}
