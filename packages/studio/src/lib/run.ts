import type { DemoDetail, RecordRunView, StepStatus } from '../../shared/api.ts';

export type RunFailure = NonNullable<RecordRunView['failure']>;

/** The failure still to fix: from the last recording run, unless that run ended well. */
export function activeFailure(run: RecordRunView | undefined): RunFailure | undefined {
  if (!run || run.passed === true) return undefined;
  return run.failure;
}

/** What a frame shows: what the running job does with it, else what its Take is. */
export type FrameState = StepStatus | 'fresh' | 'drifted' | 'stale' | 'missing';

/** Step -1 is the Setup, which is replayed but never filmed. `recording`: a record job holds the Demo. */
export function frameState(demo: DemoDetail, step: number, recording: boolean): FrameState {
  const run = demo.run;
  const failure = activeFailure(run);
  if (step < 0) {
    if (recording && run) return run.setup === 'failed' ? 'failed' : run.setup === 'passed' ? 'replayed' : 'pending';
    return failure?.step === -1 ? 'failed' : 'idle';
  }
  const live = recording ? run?.steps[step] : undefined;
  if (live && live !== 'idle') return live;
  const take = demo.media.takes[step];
  if (failure?.step === step && take?.status !== 'fresh') return 'failed';
  if (!take) return 'missing';
  if (take.status === 'stale') return 'stale';
  return take.drifted ? 'drifted' : 'fresh';
}

export const FRAME_LABEL: Record<FrameState, [text: string, tone: 'ok' | 'bad' | 'live' | 'fix' | 'idle']> = {
  idle: ['Not filmed', 'idle'],
  pending: ['Queued', 'idle'],
  replaying: ['Replaying', 'live'],
  replayed: ['Replayed', 'idle'],
  filming: ['Filming', 'live'],
  filmed: ['Filmed', 'ok'],
  failed: ['Failed', 'bad'],
  'not-reached': ['Not reached', 'idle'],
  fresh: ['Filmed', 'ok'],
  drifted: ['Filmed', 'ok'],
  stale: ['Changed', 'fix'],
  missing: ['Not filmed', 'idle'],
};

/** Whether an accepted Repair in the last run changed this Step (-1: Setup). */
export function wasRepaired(run: RecordRunView | undefined, step: number): boolean {
  return run?.repairs.some((r) => r.accepted && r.step === step) ?? false;
}

/** Steps without a fresh Take: what "Record" films by default. */
export function unfilmed(demo: DemoDetail): number[] {
  return demo.plan.steps.flatMap((_, i) => (demo.media.takes[i]?.status === 'fresh' ? [] : [i]));
}

export function placeOf(step: number, action?: number): string {
  const where = step < 0 ? 'Setup' : `Step ${step + 1}`;
  return action === undefined ? where : `${where}, Action ${action + 1}`;
}
