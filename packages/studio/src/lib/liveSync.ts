// Whether the Live Page is where the Plan would have it. The author browses freely, so before a Pick or Teach writes
// an Action at some point of the Plan, the Studio checks that the page last matched the Plan at that same point.
// Known limit: state that changes without changing the URL (a single-page app's panels) is not detected.
import { actionsBefore } from '../../../core/src/plan/before.ts';
import type { Plan } from '../../shared/api.ts';

/** Where the Live Page last matched the Plan: what the Plan had done by then, and the page's URL at that moment. */
export interface LiveSync {
  key: string;
  url: string;
}

/** A place in the Plan: just before Action `action` of Step `step` (-1 = Setup). */
export interface PlanPoint {
  step: number;
  action: number;
}

/**
 * Identifies the page state the Plan reaches at a point: its start path and every Action before it, without
 * Fingerprints (filming refreshes those). Equal keys mean the same page state, e.g. the end of a Step and the start
 * of the next.
 */
export function prefixKey(plan: Plan, at: PlanPoint): string {
  const actions = actionsBefore(plan, at.step, at.action);
  return JSON.stringify([plan.startPath, actions], (k, v) => (k === 'fingerprint' || k === 'toFingerprint' ? undefined : v));
}

/** Where a Pick or Teach appends in the selected Step: after its last Action (Setup when `step` is -1). */
export function endOf(plan: Plan, step: number): PlanPoint {
  if (step < 0) return { step: -1, action: plan.setup?.length ?? 0 };
  if (!plan.steps.length) return { step: 0, action: 0 };
  const at = Math.min(step, plan.steps.length - 1);
  return { step: at, action: plan.steps[at].actions.length };
}

/** The Live Page at the very start of the Plan: just opened on the start path, nothing done yet. */
export function startOf(plan: Plan): PlanPoint {
  return { step: plan.setup?.length ? -1 : 0, action: 0 };
}

const urlKey = (url: string): string => {
  try {
    const u = new URL(url);
    return u.origin + u.pathname + u.search;
  } catch {
    return url;
  }
};

/**
 * Why writing at `at` would not match the Plan: 'unknown' when nothing is known about the Live Page, 'elsewhere'
 * when it last matched another point (or the Plan changed before that point since), 'url' when the author browsed
 * to another address since. Null when the Live Page is in step with the Plan.
 */
export function offPlan(sync: LiveSync | null, plan: Plan, at: PlanPoint, url: string): 'unknown' | 'elsewhere' | 'url' | null {
  if (!sync) return 'unknown';
  if (prefixKey(plan, at) !== sync.key) return 'elsewhere';
  if (urlKey(url) !== urlKey(sync.url)) return 'url';
  return null;
}

/** What a "Go to" Action needs for the Live Page's URL: a path when it is on the Plan's origin, else the whole URL. */
export function gotoPathFor(url: string, planUrl: string): string {
  try {
    const u = new URL(url);
    return u.origin === new URL(planUrl).origin ? u.pathname + u.search + u.hash : u.href;
  } catch {
    return url;
  }
}
