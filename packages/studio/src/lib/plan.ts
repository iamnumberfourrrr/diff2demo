import type { Action, ClickModifier, Fingerprint, Plan, Step, WaitCondition } from '../../shared/api.ts';
import { appendTaught } from '../../../core/src/plan/taught.ts';

export type ActionKind = Action['action'];

/** Kinds the editor offers. `wait` covers both fixed seconds and until-narration. */
export const ACTION_KINDS: readonly ActionKind[] = [
  'goto', 'click', 'hover', 'highlight', 'fill', 'select', 'press', 'scroll', 'drag', 'wait', 'waitUntil',
];

export const ACTION_LABEL: Record<ActionKind, string> = {
  goto: 'Go to',
  click: 'Click',
  hover: 'Hover',
  highlight: 'Highlight',
  fill: 'Fill',
  select: 'Select option',
  press: 'Press key',
  scroll: 'Scroll',
  drag: 'Drag',
  wait: 'Wait',
  waitUntil: 'Wait until',
};

export const WAIT_CONDITION_LABEL: Record<WaitCondition, string> = {
  visible: 'an element appears',
  hidden: 'an element disappears',
  text: 'text appears',
  url: 'the URL contains',
  'network-idle': 'the network is idle',
};

/** Modifier keys the click editor offers; ControlOrMeta follows the author's OS. */
export const CLICK_MODIFIERS: readonly ClickModifier[] = ['ControlOrMeta', 'Shift', 'Alt', 'Control', 'Meta'];

export const CLICK_MODIFIER_LABEL: Record<ClickModifier, string> = {
  ControlOrMeta: 'Cmd/Ctrl',
  Shift: 'Shift',
  Alt: 'Alt/Option',
  Control: 'Control',
  Meta: 'Cmd/Windows',
};

export function selectorOf(a: Action): string | undefined {
  return 'selector' in a ? a.selector : undefined;
}

export function defaultAction(kind: ActionKind, selector = ''): Action {
  switch (kind) {
    case 'goto':
      return { action: 'goto', path: '/' };
    case 'click':
    case 'hover':
    case 'highlight':
      return { action: kind, selector };
    case 'fill':
      return { action: 'fill', selector, value: '' };
    case 'select':
      return { action: 'select', selector, value: '' };
    case 'press':
      return { action: 'press', key: 'Enter' };
    case 'scroll':
      return { action: 'scroll' };
    case 'drag':
      return { action: 'drag', selector, to: '' };
    case 'wait':
      return { action: 'wait', seconds: 1 };
    case 'waitUntil':
      // Waiting is usually dead air: left out of the video unless the author wants it seen.
      return { action: 'waitUntil', until: 'visible', value: selector, cut: true };
  }
}

/** Switch an Action's kind, keeping its selector when it has one. */
export function changeKind(a: Action, kind: ActionKind): Action {
  if (a.action === kind) return a;
  return defaultAction(kind, selectorOf(a) ?? '');
}

/** One-line technical notation with selectors, for comparing a Repair with what it replaces. */
export function actionNotation(a: Action): string {
  switch (a.action) {
    case 'goto':
      return `Go to ${a.path}`;
    case 'click': {
      const held = 'modifiers' in a && a.modifiers?.length ? ` [${a.modifiers.map((m) => CLICK_MODIFIER_LABEL[m]).join('+')}]` : '';
      return `${a.double ? 'Double-click' : 'Click'} ${a.selector}${held}`;
    }
    case 'hover':
    case 'highlight':
      return `${ACTION_LABEL[a.action]} ${a.selector}`;
    case 'fill':
      return `Fill ${a.selector} with "${a.value}"`;
    case 'select':
      return `Select "${a.value}" in ${a.selector}`;
    case 'press':
      return `Press ${a.key}`;
    case 'scroll':
      if (a.selector) return `Scroll ${a.selector}`;
      return a.by === undefined ? 'Scroll the page' : `Scroll ${a.by} px`;
    case 'drag':
      return `Drag ${a.selector} to ${a.to}`;
    case 'wait':
      return a.until === 'narration' ? 'Wait for the Narration' : `Wait ${a.seconds ?? 0} s${a.cut ? ' (cut)' : ''}`;
    case 'waitUntil':
      return `Wait until ${WAIT_CONDITION_LABEL[a.until]}${a.value ? ` ${a.value}` : ''}${a.cut ? ' (cut)' : ''}`;
  }
}

/** Actions of a Step; step -1 is the Setup. */
export function actionsOf(plan: Plan, step: number): Action[] {
  if (step < 0) return plan.setup ?? [];
  return plan.steps[step]?.actions ?? [];
}

export function replaceAt<T>(list: readonly T[], i: number, item: T): T[] {
  return list.map((x, j) => (j === i ? item : x));
}

export function removeAt<T>(list: readonly T[], i: number): T[] {
  return list.filter((_, j) => j !== i);
}

export function moveIn<T>(list: readonly T[], i: number, dir: -1 | 1): T[] {
  const j = i + dir;
  const next = [...list];
  if (j < 0 || j >= next.length) return next;
  [next[i], next[j]] = [next[j], next[i]];
  return next;
}

export function setActions(plan: Plan, step: number, actions: Action[]): Plan {
  if (step < 0) return { ...plan, setup: actions };
  const current = plan.steps[step];
  if (!current) return plan;
  return { ...plan, steps: replaceAt(plan.steps, step, { ...current, actions }) };
}

export function setNarration(plan: Plan, step: number, narration: string): Plan {
  const current = plan.steps[step];
  if (!current) return plan;
  return { ...plan, steps: replaceAt(plan.steps, step, { ...current, narration }) };
}

export function addStep(plan: Plan): Plan {
  const blank: Step = { narration: '', actions: [] };
  return { ...plan, steps: [...plan.steps, blank] };
}

export function removeStep(plan: Plan, step: number): Plan {
  return { ...plan, steps: removeAt(plan.steps, step) };
}

export function moveStep(plan: Plan, step: number, dir: -1 | 1): Plan {
  return { ...plan, steps: moveIn(plan.steps, step, dir) };
}

/** A Repair side as narration plus Actions; a Setup side has no narration. */
export function repairSide(x: Step | Action[]): { narration?: string; actions: Action[] } {
  return Array.isArray(x) ? { actions: x } : { narration: x.narration, actions: x.actions };
}

export interface RepairRow {
  was?: string;
  now?: string;
}

/** Action-by-action comparison of a Repair. Unchanged rows have `was === now`. */
export function repairRows(before: Step | Action[], after: Step | Action[]): RepairRow[] {
  const a = repairSide(before).actions;
  const b = repairSide(after).actions;
  const rows: RepairRow[] = [];
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const x: Action | undefined = a[i];
    const y: Action | undefined = b[i];
    rows.push({ was: x && actionNotation(x), now: y && actionNotation(y) });
  }
  return rows;
}

/** The element an Action points at, in the words on screen: Fingerprint name or text, else readable bits of its selector. */
function elementWords(selector: string | undefined, fp: Fingerprint | undefined): string {
  const name = fp?.name ?? fp?.text;
  const role = fp?.role ? ROLE_WORDS[fp.role] ?? fp.role : undefined;
  if (name) return role ? `the "${name}" ${role}` : `"${name}"`;
  const sel = selector ?? '';
  const inner = sel.split(' >>> ').at(-1) ?? sel;
  const quoted = /(?:name|text)=\\?"([^"\\]+)/.exec(inner)?.[1] ?? /^text=(.+)$/.exec(inner)?.[1];
  if (quoted) return `"${quoted}"`;
  const testId = /data-(?:testid|test|qa)="?([^"\]]+)/.exec(inner)?.[1];
  if (testId) return `the ${testId.replace(/[-_]+/g, ' ')} element`;
  if (fp?.testId) return `the ${fp.testId.replace(/[-_]+/g, ' ')} element`;
  return role ? `the ${role}` : 'the element';
}

const ROLE_WORDS: Record<string, string> = {
  button: 'button', link: 'link', textbox: 'field', searchbox: 'search field', combobox: 'dropdown', checkbox: 'checkbox',
  radio: 'option', tab: 'tab', menuitem: 'menu item', heading: 'heading', img: 'image', switch: 'switch', option: 'option',
};

/** Plain words for an Action, as the author would say it: never a selector when the element has a name. */
export function describeAction(a: Action): string {
  const what = 'selector' in a ? elementWords(a.selector, a.fingerprint) : '';
  switch (a.action) {
    case 'goto': return `Go to ${a.path}`;
    case 'click': {
      const verb = a.double ? 'double-click' : 'click';
      const held = a.modifiers?.length ? `${a.modifiers.map((m) => CLICK_MODIFIER_LABEL[m]).join('+')}-${verb}` : verb[0]!.toUpperCase() + verb.slice(1);
      return `${held} ${what}`;
    }
    case 'hover': return `Point at ${what}`;
    case 'highlight': return `Highlight ${what}`;
    case 'fill': return a.value === '' ? `Clear ${what}` : `Type "${a.value}" into ${what}`;
    case 'select': return `Choose "${a.value}" in ${what}`;
    case 'press': return a.selector ? `Press ${a.key} in ${what}` : `Press ${a.key}`;
    case 'scroll': return a.selector ? `Scroll to ${what}` : `Scroll ${a.by !== undefined && a.by < 0 ? 'up' : 'down'} the page`;
    case 'drag': return `Drag ${what} onto ${elementWords(a.to, a.toFingerprint)}`;
    case 'wait': return a.until === 'narration' ? 'Wait for the Narration to finish' : `Wait ${a.seconds ?? 0} s${a.cut ? ', cut from the video' : ''}`;
    case 'waitUntil': {
      const cut = a.cut ? ', cut from the video' : '';
      switch (a.until) {
        case 'visible': return `Wait until ${elementWords(a.value, undefined)} appears${cut}`;
        case 'hidden': return `Wait until ${elementWords(a.value, undefined)} disappears${cut}`;
        case 'text': return `Wait until "${a.value}" appears${cut}`;
        case 'url': return `Wait until the address contains ${a.value}${cut}`;
        case 'network-idle': return `Wait until the page settles${cut}`;
      }
    }
  }
}

/** Appends Actions to a Step (Setup when `step` is -1); a Plan with no Steps gets its first one. Taught continuations merge. */
export function appendActions(plan: Plan, step: number, actions: Action[]): Plan {
  if (!actions.length) return plan;
  if (step < 0) return { ...plan, setup: appendTaught(plan.setup ?? [], actions) };
  if (!plan.steps.length) return { ...plan, steps: [{ narration: '', actions: appendTaught([], actions) }] };
  const at = Math.min(step, plan.steps.length - 1);
  return setActions(plan, at, appendTaught(plan.steps[at].actions, actions));
}

/** Points an existing Action (its drop target when `field` is 'to') at a picked element. */
export function retargetAction(plan: Plan, step: number, action: number, field: 'selector' | 'to', selector: string, fingerprint: Fingerprint): Plan {
  const list = actionsOf(plan, step);
  const a = list[action];
  if (!a) return plan;
  let next: Action = a;
  if (field === 'to' && a.action === 'drag') next = { ...a, to: selector, toFingerprint: fingerprint };
  else if (field === 'selector' && 'selector' in a) next = { ...a, selector, fingerprint };
  return setActions(plan, step, replaceAt(list, action, next));
}
