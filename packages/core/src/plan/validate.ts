import type { Plan } from './types.ts';
import { ACTION_NAMES, CLICK_MODIFIERS, WAIT_CONDITIONS } from './types.ts';

export type Json = Record<string, unknown>;

export const asObject = (v: unknown): Json | undefined =>
  v && typeof v === 'object' && !Array.isArray(v) ? (v as Json) : undefined;

const isStr = (v: unknown): v is string => typeof v === 'string';
const isPoint = (v: unknown) => Array.isArray(v) && v.length === 2 && v.every((n) => typeof n === 'number' && n >= 0 && n <= 1);

/** Problems with one Action, as human-readable strings prefixed by `where`. */
function checkAction(v: unknown, where: string): string[] {
  const a = asObject(v);
  if (!a) return [`${where}: not an object`];
  const name = a.action;
  if (!ACTION_NAMES.some((n) => n === name)) return [`${where}: unknown action ${JSON.stringify(name)} (allowed: ${ACTION_NAMES.join(', ')})`];
  const errs: string[] = [];
  const need = (k: string, allowEmpty = false) => {
    const x = a[k];
    if (!isStr(x) || (!allowEmpty && !x.trim())) errs.push(`${where}: "${name}" needs string "${k}"`);
  };
  switch (name) {
    case 'goto': need('path'); break;
    case 'click':
      need('selector');
      if (a.modifiers !== undefined && (!Array.isArray(a.modifiers) || !a.modifiers.every((m) => CLICK_MODIFIERS.includes(m)))) {
        errs.push(`${where}: "modifiers" must be an array of ${CLICK_MODIFIERS.join(', ')}`);
      }
      if (a.double !== undefined && typeof a.double !== 'boolean') errs.push(`${where}: "double" must be true or false`);
      break;
    case 'hover': case 'highlight': need('selector'); break;
    case 'fill': case 'select': need('selector'); need('value', true); break;
    case 'press': need('key'); if (a.selector !== undefined) need('selector'); break;
    case 'scroll':
      if (a.selector !== undefined) need('selector');
      if (a.by !== undefined && typeof a.by !== 'number') errs.push(`${where}: "by" must be a number`);
      break;
    case 'drag':
      need('selector'); need('to');
      if (a.toAt !== undefined && !isPoint(a.toAt)) errs.push(`${where}: "toAt" must be [fx, fy] within 0..1`);
      break;
    case 'wait':
      if (a.seconds !== undefined && !(typeof a.seconds === 'number' && a.seconds >= 0)) errs.push(`${where}: "seconds" must be a number >= 0`);
      if (a.until !== undefined && a.until !== 'narration') errs.push(`${where}: "until" may only be "narration"`);
      if (a.cut !== undefined && typeof a.cut !== 'boolean') errs.push(`${where}: "cut" must be true or false`);
      if (a.cut === true && a.until === 'narration') errs.push(`${where}: a wait "until narration" can't be cut: the Narration is heard over it`);
      break;
    case 'waitUntil':
      if (!WAIT_CONDITIONS.some((c) => c === a.until)) errs.push(`${where}: "until" must be one of ${WAIT_CONDITIONS.join(', ')}`);
      else if (a.until !== 'network-idle') need('value');
      if (a.timeout !== undefined && !(typeof a.timeout === 'number' && a.timeout > 0)) errs.push(`${where}: "timeout" must be a number of seconds > 0`);
      if (a.cut !== undefined && typeof a.cut !== 'boolean') errs.push(`${where}: "cut" must be true or false`);
      break;
  }
  if (a.at !== undefined && !isPoint(a.at)) errs.push(`${where}: "at" must be [fx, fy] within 0..1`);
  if (a.waitFor !== undefined && !isStr(a.waitFor)) errs.push(`${where}: "waitFor" must be a selector string`);
  return errs;
}

/**
 * Throws one Error listing every problem; returns the input typed as a Plan.
 * `draft`: a Plan still being written in the Studio, which may have no Steps yet and Steps without Narration.
 */
export function validatePlan(input: unknown, o: { draft?: boolean } = {}): Plan {
  const p = asObject(input) ?? {};
  const steps = p.steps;
  if (p.version === undefined && Array.isArray(steps) && steps.some((s) => asObject(s)?.say !== undefined)) {
    throw new Error('This is a v1 plan (steps use "say"). diff2demo reads Plan v2 only: see "Plan v2" in the README');
  }
  const errs: string[] = [];
  if (p.version !== 2) errs.push('"version" must be 2');
  if (!isStr(p.title) || !p.title.trim()) errs.push('"title" is required');
  if (!isStr(p.startPath)) errs.push('"startPath" is required');
  if (p.setup !== undefined) {
    if (!Array.isArray(p.setup)) errs.push('"setup" must be an array of actions');
    else p.setup.forEach((a, j) => errs.push(...checkAction(a, `setup[${j}]`)));
  }
  if (!Array.isArray(steps) || (!o.draft && !steps.length)) errs.push('"steps" must be a non-empty array');
  else steps.forEach((v, i) => {
    const s = asObject(v);
    const w = `steps[${i}]`;
    if (!isStr(s?.narration) || (!o.draft && !s.narration.trim())) errs.push(`${w}: "narration" is required`);
    if (!Array.isArray(s?.actions)) errs.push(`${w}: "actions" must be an array`);
    else s.actions.forEach((a, j) => errs.push(...checkAction(a, `${w}.actions[${j}]`)));
  });
  if (errs.length) throw new Error('Invalid plan:\n  ' + errs.join('\n  '));
  return input as Plan; // shape checked above
}

/** The first JSON object in model output (tolerates prose or code fences around it). */
export function extractJson(text: string): unknown {
  const start = text.indexOf('{');
  const end = text.lastIndexOf('}');
  if (start < 0 || end < start) throw new Error('No JSON object in model output:\n' + text.slice(0, 2000));
  return JSON.parse(text.slice(start, end + 1));
}

export function parsePlan(text: string): Plan {
  return validatePlan(extractJson(text));
}
