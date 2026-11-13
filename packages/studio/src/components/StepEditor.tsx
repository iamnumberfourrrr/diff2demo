import type { Plan } from '../../shared/api.ts';
import { actionsOf, setActions, setNarration } from '../lib/plan.ts';
import { ActionList } from './ActionList.tsx';

/** Narration of one Step. The Inspector places it above the voice and the Guide shot. */
export function NarrationField({
  plan,
  step,
  locked,
  edit,
}: {
  plan: Plan;
  step: number;
  locked: boolean;
  edit: (change: (p: Plan) => Plan) => void;
}) {
  return (
    <label className="field narration">
      <span>Narration</span>
      <textarea
        className="textarea"
        value={plan.steps[step]?.narration ?? ''}
        disabled={locked}
        onChange={(e) => edit((p) => setNarration(p, step, e.target.value))}
      />
    </label>
  );
}

/** Actions of one Step, or of the Setup when `step` is -1. */
export function StepActions({
  plan,
  step,
  locked,
  pickBlocked,
  action,
  failedAction,
  edit,
  onSelectAction,
  onPick,
}: {
  plan: Plan;
  step: number;
  locked: boolean;
  pickBlocked?: string;
  action?: number;
  failedAction?: number;
  edit: (change: (p: Plan) => Plan) => void;
  onSelectAction: (action: number) => void;
  onPick: (action: number, field: 'selector' | 'to') => void;
}) {
  return (
    <ActionList
      actions={actionsOf(plan, step)}
      locked={locked}
      pickBlocked={pickBlocked}
      selected={action}
      failed={failedAction}
      onSelect={onSelectAction}
      onChange={(next) => edit((p) => setActions(p, step, next))}
      onPick={onPick}
    />
  );
}
