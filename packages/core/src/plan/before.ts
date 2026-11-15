import type { Action, Plan } from './types.ts';

/** Setup and every Action before Action `action` of Step `step` (-1 = Setup); `action` may be the Step's length. */
export function actionsBefore(plan: Plan, step: number, action: number): Action[] {
  if (step < 0) return (plan.setup ?? []).slice(0, action);
  return [...(plan.setup ?? []), ...plan.steps.slice(0, step).flatMap((s) => s.actions), ...(plan.steps[step]?.actions ?? []).slice(0, action)];
}
