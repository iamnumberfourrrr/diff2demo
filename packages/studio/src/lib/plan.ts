import type { Action, ClickModifier, Plan, Step, WaitCondition } from '../../shared/api.ts';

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

/** One-line description for the storyboard notation. */
export function describeAction(a: Action): string {
  switch (a.action) {
    case 'goto':
      return `Go to ${a.path}`;
    case 'click': {
      const held = 'modifiers' in a && a.modifiers?.length ? ` [${a.modifiers.map((m) => CLICK_MODIFIER_LABEL[m]).join('+')}]` : '';
      return `Click ${a.selector}${held}`;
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
    rows.push({ was: x && describeAction(x), now: y && describeAction(y) });
  }
  return rows;
}
