// Element picker for the Studio: drives the Target App unfilmed to just before one Action, then turns a clicked point
// into a selector that matches exactly one element, with the Fingerprint Rehearsal uses to find it again.
import type { ElementHandle, Frame, Page } from 'playwright';
import { Actor } from './engine/actor.ts';
import type { TargetField } from './engine/actor.ts';
import type { BrowserConfig, SessionOptions } from './engine/browser.ts';
import { openSession } from './engine/browser.ts';
import { captureFingerprint, locateAll } from './engine/locate.ts';
import { OVERLAY } from './engine/overlay.ts';
import type { Action, Box, Fingerprint, Plan } from './plan/types.ts';

export interface PickCandidate {
  box: Box;
  selector: string;
  alternatives: string[];
  fingerprint: Fingerprint;
}

export interface PickerOptions {
  browser: BrowserConfig;
  session: SessionOptions;
  baseUrl: string;
}

export interface PickerSession {
  viewport: { width: number; height: number };
  screenshot(file: string): Promise<void>;
  pick(x: number, y: number): Promise<PickCandidate>;
  close(): Promise<void>;
}

/** Opens the Target App unfilmed at just before Action `action` of Step `step` (-1 = Setup). */
export async function openPicker(plan: Plan, step: number, action: number, o: PickerOptions): Promise<PickerSession> {
  const target = step < 0 ? plan.setup?.[action] : plan.steps[step]?.actions[action];
  if (!target) throw new Error(`There is no Action ${action + 1} in ${step < 0 ? 'Setup' : `Step ${step + 1}`}`);
  const before: Action[] = [];
  if (step < 0) {
    before.push(...(plan.setup ?? []).slice(0, action));
  } else {
    before.push(...(plan.setup ?? []));
    for (const s of plan.steps.slice(0, step)) before.push(...s.actions);
    before.push(...(plan.steps[step]?.actions ?? []).slice(0, action));
  }

  const session = await openSession(o.browser, o.session);
  const { page, viewport } = session;
  try {
    await page.addInitScript(OVERLAY);
    const actor = new Actor({ page, viewport, baseUrl: o.baseUrl, paced: false });
    await actor.perform({ action: 'goto', path: plan.startPath });
    for (const a of before) await actor.perform(a);
  } catch (e) {
    await session.close();
    throw new Error(`Cannot reach that Action: ${(e as Error).message.split('\n')[0]}`);
  }
  return {
    viewport,
    screenshot: (file) => page.screenshot({ path: file }).then(() => undefined),
    pick: (x, y) => pickAt(page, x, y),
    close: () => session.close(),
  };
}

/** Writes a picked selector and its Fingerprint into Action `action` of Step `step` (-1 = Setup). */
export function applyPick(plan: Plan, step: number, action: number, field: TargetField, selector: string, fingerprint: Fingerprint): void {
  const a = (step < 0 ? plan.setup : plan.steps[step]?.actions)?.[action];
  if (!a) throw new Error(`There is no Action ${action + 1} to apply to`);
  if (field === 'to') {
    if (a.action !== 'drag') throw new Error(`Action ${action + 1} has no drop target`);
    a.to = selector;
    a.toFingerprint = fingerprint;
    return;
  }
  if (!('selector' in a)) throw new Error(`Action ${action + 1} has no selector`);
  a.selector = selector;
  a.fingerprint = fingerprint;
}

interface ElementDesc {
  testIds: string[];
  idSel?: string;
  css: string;
}

// Runs in the page; must stay self-contained (no closures over this module).
function describeElement(e: Element): ElementDesc {
  const testIds = ['data-testid', 'data-test', 'data-qa'].flatMap((n) => {
    const v = e.getAttribute(n);
    return v ? [`[${n}=${JSON.stringify(v)}]`] : [];
  });
  const parts: string[] = [];
  let cur: Element | null = e;
  while (cur && cur.tagName !== 'HTML') {
    const node: Element = cur;
    if (node.id) {
      parts.unshift('#' + CSS.escape(node.id));
      break;
    }
    const sameTag = node.parentElement ? [...node.parentElement.children].filter((c) => c.tagName === node.tagName) : [node];
    parts.unshift(node.tagName.toLowerCase() + (sameTag.length > 1 ? `:nth-of-type(${sameTag.indexOf(node) + 1})` : ''));
    cur = node.parentElement;
  }
  return { testIds, idSel: e.id ? '#' + CSS.escape(e.id) : undefined, css: parts.join(' > ') };
}

/** Keeps the candidates that match exactly one element, as full selectors below `prefix` (a frame chain ending in ` >>> `). */
async function uniqueSelectors(page: Page, prefix: string, cands: string[]): Promise<string[]> {
  const out: string[] = [];
  for (const c of new Set(cands)) {
    if ((await locateAll(page, prefix + c).count()) === 1) out.push(prefix + c);
  }
  return out;
}

async function pickAt(page: Page, x: number, y: number): Promise<PickCandidate> {
  let frame: Frame = page.mainFrame();
  let px = x;
  let py = y;
  let prefix = '';
  for (let depth = 0; ; depth++) {
    if (depth > 8) throw new Error('Frames nest too deeply at that point');
    const handle = await frame.evaluateHandle((p: { x: number; y: number }) => document.elementFromPoint(p.x, p.y), { x: px, y: py });
    const el = handle.asElement();
    if (!el) throw new Error('Nothing is at that point');
    if ((await el.evaluate((e) => e.tagName)) !== 'IFRAME') return candidateFor(page, prefix, el);

    const child = await el.contentFrame();
    const box = await el.boundingBox();
    if (!child || !box) throw new Error('That frame cannot be entered');
    const [borderX, borderY] = await el.evaluate((e): [number, number] => [e.clientLeft, e.clientTop]);
    const d = await el.evaluate(describeElement);
    const [frameSel] = await uniqueSelectors(page, prefix, [...d.testIds, ...(d.idSel ? [d.idSel] : []), d.css]);
    if (!frameSel) throw new Error('No unique selector for the frame at that point');
    prefix = frameSel + ' >>> ';
    frame = child;
    px -= box.x + borderX;
    py -= box.y + borderY;
  }
}

async function candidateFor(page: Page, prefix: string, el: ElementHandle<Element>): Promise<PickCandidate> {
  const d = await el.evaluate(describeElement);
  const loc = locateAll(page, prefix + d.css).first();
  const box = await loc.boundingBox();
  if (!box) throw new Error('That element has no box');
  const fingerprint = await captureFingerprint(loc, box);
  const cands = [
    ...d.testIds,
    ...(d.idSel ? [d.idSel] : []),
    ...(fingerprint.role && fingerprint.name ? [`role=${fingerprint.role}[name=${JSON.stringify(fingerprint.name)}]`] : []),
    ...(fingerprint.text && fingerprint.text.length <= 80 && !/["\\]/.test(fingerprint.text) ? [`text="${fingerprint.text}"`] : []),
    d.css,
  ];
  const [selector, ...alternatives] = await uniqueSelectors(page, prefix, cands);
  if (!selector) throw new Error('No selector matches exactly one element there; pick another point');
  return { box, selector, alternatives, fingerprint };
}
