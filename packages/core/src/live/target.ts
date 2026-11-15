// What is at a point of the Live Page: the element (through iframes), its plain-words label, and selectors that
// match it alone, with the Fingerprint filming uses to find it again.
import type { ElementHandle, Frame, Page } from 'playwright';
import { captureFingerprint, locateAll } from '../engine/locate.ts';
import type { Box } from '../plan/types.ts';
import type { LiveOption, LiveTarget } from './types.ts';

interface ElementDesc {
  testIds: string[];
  idSel?: string;
  css: string;
}

interface Traits {
  tag: string;
  kind: LiveTarget['kind'];
  options?: LiveOption[];
  /** Implicit role words and accessible-name guess, for cheap hover labels. */
  role: string;
  name: string;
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
  // The document root (an empty spot of a frame) has no path below <html>: name it.
  return { testIds, idSel: e.id ? '#' + CSS.escape(e.id) : undefined, css: parts.join(' > ') || e.tagName.toLowerCase() };
}

// Runs in the page; must stay self-contained.
function traitsOf(e: Element): Traits {
  const tag = e.tagName.toLowerCase();
  const type = (e.getAttribute('type') ?? '').toLowerCase();
  const textTypes = ['', 'text', 'search', 'email', 'url', 'tel', 'password', 'number'];
  const html = e as HTMLElement;
  let kind: Traits['kind'] = 'other';
  if (tag === 'textarea' || html.isContentEditable || (tag === 'input' && textTypes.includes(type))) kind = 'text';
  if (tag === 'select') kind = 'select';
  const options = tag === 'select'
    ? [...(e as HTMLSelectElement).options].map((o) => ({ value: o.value, label: (o.label || o.text).trim() }))
    : undefined;
  const explicit = e.getAttribute('role');
  const implicit: Record<string, string> = {
    button: 'button', a: e.hasAttribute('href') ? 'link' : '', select: 'combobox', textarea: 'textbox', img: 'img',
    h1: 'heading', h2: 'heading', h3: 'heading', h4: 'heading', h5: 'heading', h6: 'heading', li: 'listitem', summary: 'button',
  };
  const inputRole: Record<string, string> = { checkbox: 'checkbox', radio: 'radio', submit: 'button', button: 'button', range: 'slider', search: 'searchbox' };
  const role = explicit ?? (tag === 'input' ? inputRole[type] ?? (kind === 'text' ? 'textbox' : '') : implicit[tag] ?? '');
  const byId = (ids: string | null) => (ids ?? '').split(/\s+/).map((id) => document.getElementById(id)?.textContent ?? '').join(' ');
  const labelFor = e.id ? document.querySelector(`label[for="${CSS.escape(e.id)}"]`)?.textContent : undefined;
  const wrapping = e.closest('label')?.textContent;
  const name = [
    e.getAttribute('aria-label'), byId(e.getAttribute('aria-labelledby')), labelFor, kind !== 'other' ? wrapping : undefined,
    e.getAttribute('placeholder'), e.getAttribute('title'), e.getAttribute('alt'), kind === 'other' ? html.innerText : undefined,
  ].map((s) => (s ?? '').replace(/\s+/g, ' ').trim()).find(Boolean) ?? '';
  return { tag, kind, options, role, name: name.slice(0, 60) };
}

const ROLE_WORDS: Record<string, string> = {
  button: 'button', link: 'link', textbox: 'text field', searchbox: 'search field', combobox: 'dropdown', listbox: 'list',
  checkbox: 'checkbox', radio: 'radio button', switch: 'switch', slider: 'slider', tab: 'tab', menuitem: 'menu item',
  option: 'option', heading: 'heading', img: 'image', listitem: 'list item', row: 'row', cell: 'cell', dialog: 'dialog',
};

/** Plain words for an element: `button "Save"`, `text field "Search"`, `heading "Tasks"`, or `"Some text"`. */
export function labelOf(role: string | undefined, name: string | undefined, tag: string): string {
  const word = role ? ROLE_WORDS[role] ?? role : '';
  const n = name?.trim();
  if (word && n) return `${word} "${n}"`;
  if (n) return `"${n}"`;
  return word || `<${tag}>`;
}

/**
 * Keeps the candidates that match exactly one element, and that element is `el`, as full selectors below `prefix`
 * (a frame chain ending in ` >>> `). A text or role candidate of a container can match a child with the same text.
 */
async function uniqueSelectors(page: Page, prefix: string, cands: string[], el: ElementHandle<Element>): Promise<string[]> {
  const out: string[] = [];
  for (const c of new Set(cands)) {
    const loc = locateAll(page, prefix + c);
    if ((await loc.count()) !== 1) continue;
    if (await loc.evaluate((found, picked) => found === picked, el).catch(() => false)) out.push(prefix + c);
  }
  return out;
}

interface Hit {
  el: ElementHandle<Element>;
  /** Frame chain (`a >>> b >>> `), only resolved when `selectors` was asked for. */
  prefix: string;
}

/**
 * The element at a viewport point, entering iframes. `selectors`: also resolve a unique selector for each frame.
 * `skip`: an element to look past, with its contents (a dragged card under the pointer, to find where it is dropped).
 */
async function elementAt(page: Page, x: number, y: number, selectors: boolean, skip?: ElementHandle<Element>): Promise<Hit> {
  let frame: Frame = page.mainFrame();
  let px = x;
  let py = y;
  let prefix = '';
  const skipFrame = skip ? await skip.ownerFrame() : null;
  for (let depth = 0; ; depth++) {
    if (depth > 8) throw new Error('Frames nest too deeply at that point');
    // A handle is usable only in its own frame.
    const ignore = skipFrame === frame ? skip : undefined;
    const handle = await frame.evaluateHandle(
      (p: { x: number; y: number; ignore?: Element }) => document.elementsFromPoint(p.x, p.y).find((e) => !p.ignore?.contains(e)) ?? null,
      { x: px, y: py, ignore },
    );
    const el = handle.asElement();
    if (!el) throw new Error('Nothing is at that point');
    if ((await el.evaluate((e) => e.tagName)) !== 'IFRAME') return { el, prefix };

    const child = await el.contentFrame();
    const box = await frame.evaluate((e) => {
      const r = (e as Element).getBoundingClientRect();
      return { x: r.x + (e as Element).clientLeft, y: r.y + (e as Element).clientTop };
    }, el);
    if (!child) throw new Error('That frame cannot be entered');
    if (selectors) {
      const d = await el.evaluate(describeElement);
      const [frameSel] = await uniqueSelectors(page, prefix, [...d.testIds, ...(d.idSel ? [d.idSel] : []), d.css], el);
      if (!frameSel) throw new Error('No unique selector for the frame at that point');
      prefix = frameSel + ' >>> ';
    }
    frame = child;
    px -= box.x;
    py -= box.y;
  }
}

const roundBox = (b: Box): Box => ({ x: Math.round(b.x), y: Math.round(b.y), width: Math.round(b.width), height: Math.round(b.height) });

/** What a Pick at that point would choose, without resolving selectors (for hover feedback). */
export async function hoverTarget(page: Page, x: number, y: number): Promise<LiveTarget | null> {
  const hit = await elementAt(page, x, y, false).catch(() => null);
  if (!hit) return null;
  const box = await hit.el.boundingBox();
  if (!box) return null;
  const t = await hit.el.evaluate(traitsOf);
  return {
    box: roundBox(box), selector: '', alternatives: [], fingerprint: { tag: t.tag, box: roundBox(box) },
    label: labelOf(t.role, t.name, t.tag), kind: t.kind, ...(t.options && { options: t.options }),
  };
}

/** The element at that point with selectors that match it alone, best first, and its Fingerprint. `skip`: see elementAt. */
export async function pickTarget(page: Page, x: number, y: number, skip?: ElementHandle<Element>): Promise<LiveTarget> {
  const { el, prefix } = await elementAt(page, x, y, true, skip);
  const d = await el.evaluate(describeElement);
  const t = await el.evaluate(traitsOf);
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
  const [selector, ...alternatives] = await uniqueSelectors(page, prefix, cands, el);
  if (!selector) throw new Error('No selector matches exactly one element there; pick another point');
  return {
    box: roundBox(box), selector, alternatives, fingerprint,
    label: labelOf(fingerprint.role ?? t.role, fingerprint.name ?? t.name, t.tag), kind: t.kind,
    ...(t.options && { options: t.options }),
  };
}

/** Current text of a field target: input/textarea value, or a contenteditable's text. */
export async function fieldValue(page: Page, selector: string): Promise<string> {
  return locateAll(page, selector).first().evaluate((e) =>
    e instanceof HTMLInputElement || e instanceof HTMLTextAreaElement ? e.value : (e as HTMLElement).innerText, undefined, { timeout: 1000 });
}

/**
 * The field that has keyboard focus, through same-origin iframes, resolved like a Pick at a point just inside it.
 * Null when focus is on the page itself or inside a frame the page cannot see into.
 */
export async function focusedTarget(page: Page): Promise<LiveTarget | null> {
  const at = await page.evaluate(() => {
    let el: Element | null = document.activeElement;
    let x = 0;
    let y = 0;
    while (el instanceof HTMLIFrameElement) {
      const r = el.getBoundingClientRect();
      x += r.x + el.clientLeft;
      y += r.y + el.clientTop;
      el = el.contentDocument?.activeElement ?? null;
    }
    if (!el || el === el.ownerDocument.body || el === el.ownerDocument.documentElement) return null;
    const r = el.getBoundingClientRect();
    // Just inside the top-left corner: the field itself, not a child of a rich-text field.
    return { x: x + r.x + Math.min(6, r.width / 2), y: y + r.y + Math.min(6, r.height / 2) };
  });
  return at ? pickTarget(page, at.x, at.y).catch(() => null) : null;
}
