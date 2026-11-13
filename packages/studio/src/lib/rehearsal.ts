import type { RehearsalRoundView, RehearsalView, StepStatus } from '../../shared/api.ts';

export type RehearsalFailure = NonNullable<RehearsalRoundView['failure']>;
export type AcceptedRepair = NonNullable<RehearsalRoundView['repair']>;

/** The failure still to fix. Nothing once the latest Rehearsal passed. */
export function activeFailure(rehearsal: RehearsalView | undefined): RehearsalFailure | undefined {
  if (!rehearsal || rehearsal.passed === true) return undefined;
  return rehearsal.rounds.filter((r) => r.failure !== undefined).at(-1)?.failure;
}

/** Status of one frame; step -1 is the Setup. */
export function stepStatus(rehearsal: RehearsalView | undefined, step: number): StepStatus | undefined {
  if (!rehearsal) return undefined;
  return step < 0 ? rehearsal.setup : rehearsal.steps[step];
}

/** The latest Repair that was accepted for this frame. */
export function acceptedRepair(rehearsal: RehearsalView | undefined, step: number): AcceptedRepair | undefined {
  return rehearsal?.rounds
    .filter((r) => r.repair?.accepted === true && r.repair.step === step)
    .at(-1)?.repair;
}

export function placeOf(step: number, action?: number): string {
  const where = step < 0 ? 'Setup' : `Step ${step + 1}`;
  return action === undefined ? where : `${where}, Action ${action + 1}`;
}
