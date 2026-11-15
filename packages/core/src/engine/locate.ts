// Selector resolution (with `>>>` frame entry) and Fingerprints.
import type { FrameLocator, Locator, Page } from 'playwright';
import type { Box, Fingerprint } from '../plan/types.ts';

const FRAME_SEP = /\s*>>>\s*/;

/** `a >>> b >>> c` → frame chain [a, b] and inner selector c. */
export function splitFrames(selector: string): { frames: string[]; inner: string } {
  const parts = selector.split(FRAME_SEP);
  return { frames: parts.slice(0, -1), inner: parts.at(-1)! };
}

function scope(page: Page, frames: string[]): Page | FrameLocator {
  let s: Page | FrameLocator = page;
  for (const f of frames) s = s.frameLocator(f);
  return s;
}

/** All elements a selector matches (visible or not), inside any `>>>` frames. */
export function locateAll(page: Page, selector: string): Locator {
  const { frames, inner } = splitFrames(selector);
  return scope(page, frames).locator(inner);
}

/** The first visible element a selector matches. */
export function locate(page: Page, selector: string): Locator {
  return locateAll(page, selector).filter({ visible: true }).first();
}

const NO_ROLE: Record<string, true> = { generic: true, none: true, presentation: true, text: true, group: true, list: true, listitem: true, paragraph: true, img: true };

/** Identifying traits of an element, for finding it again after its selector stops matching. */
export async function captureFingerprint(loc: Locator, box: Box): Promise<Fingerprint> {
  const snap = await loc.ariaSnapshot({ timeout: 2000 }).catch(() => '');
  // First line looks like `- button "Export"` or `- textbox "Search tasks"` (Playwright's computed role and name).
  // YAML single-quotes the whole line when the name holds ": " (`- 'checkbox "Done: Milk" [checked]'`), doubling any '.
  const first = snap.trim().split('\n')[0] ?? '';
  const line = /^- '/.test(first) ? '- ' + first.slice(3).replace(/'$/, '').replace(/''/g, "'") : first;
  const m = /^- ([\w-]+)(?: "((?:[^"\\]|\\.)*)")?/.exec(line);
  const dom = await loc.evaluate((e) => ({
    tag: e.tagName.toLowerCase(),
    testId: e.getAttribute('data-testid') ?? e.getAttribute('data-test-id') ?? e.getAttribute('data-test') ?? e.getAttribute('data-qa') ?? undefined,
    text: (e as HTMLElement).innerText?.replace(/\s+/g, ' ').trim().slice(0, 80) || undefined,
  }));
  const fp: Fingerprint = { tag: dom.tag, box: roundBox(box) };
  if (m && !NO_ROLE[m[1]]) {
    fp.role = m[1];
    if (m[2]) fp.name = m[2].replace(/\\(.)/g, '$1');
  }
  if (dom.testId) fp.testId = dom.testId;
  if (dom.text) fp.text = dom.text;
  return fp;
}

const roundBox = (b: Box): Box => ({ x: Math.round(b.x), y: Math.round(b.y), width: Math.round(b.width), height: Math.round(b.height) });
const quote = (s: string) => JSON.stringify(s);

/**
 * Find the element a Fingerprint describes, preferring stable traits (test id, then role + name,
 * then exact text) and, among several matches, the one closest to where it was last seen.
 * Returns a selector for it (keeping the original's frame chain), or null.
 */
export async function findByFingerprint(page: Page, originalSelector: string, fp: Fingerprint): Promise<string | null> {
  const { frames } = splitFrames(originalSelector);
  const prefix = frames.map((f) => f + ' >>> ').join('');
  const candidates: string[] = [];
  if (fp.testId) candidates.push(`[data-testid=${quote(fp.testId)}]`, `[data-test=${quote(fp.testId)}]`, `[data-qa=${quote(fp.testId)}]`);
  if (fp.role && fp.name) candidates.push(`role=${fp.role}[name=${quote(fp.name)}s]`);
  if (fp.text) candidates.push(`${fp.tag} >> text=${quote(fp.text)}`, `text=${quote(fp.text)}`);
  if (fp.role && !fp.name && fp.text) candidates.push(`role=${fp.role} >> text=${quote(fp.text)}`);
  const center = { x: fp.box.x + fp.box.width / 2, y: fp.box.y + fp.box.height / 2 };
  for (const c of candidates) {
    const all = locateAll(page, prefix + c);
    const n = await all.count().catch(() => 0);
    let best = -1, bestDist = Infinity;
    for (let i = 0; i < n; i++) {
      const b = await all.nth(i).boundingBox().catch(() => null);
      if (!b || !b.width || !b.height) continue;
      const d = Math.hypot(b.x + b.width / 2 - center.x, b.y + b.height / 2 - center.y);
      if (d < bestDist) { best = i; bestDist = d; }
    }
    if (best >= 0) return prefix + (n > 1 ? `${c} >> nth=${best}` : c);
  }
  return null;
}

/** Accessibility tree of the frame a selector points into, for Repair. */
export async function observe(page: Page, selector?: string): Promise<string> {
  const frames = selector ? splitFrames(selector).frames : [];
  const root = scope(page, frames).locator('body');
  const tree = await root.ariaSnapshot({ timeout: 5000 }).catch((e: Error) => `(no accessibility snapshot: ${e.message.split('\n')[0]})`);
  return tree.length > 12_000 ? tree.slice(0, 12_000) + '\n…[truncated]' : tree;
}
