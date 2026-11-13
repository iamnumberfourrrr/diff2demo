import type { DemoState, Job } from '../../shared/api.ts';

export function ago(iso: string, now: number = Date.now()): string {
  const s = Math.max(0, Math.round((now - Date.parse(iso)) / 1000));
  if (s < 45) return 'just now';
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  if (h < 24) return `${h} h ago`;
  const d = Math.round(h / 24);
  return d < 30 ? `${d} d ago` : new Date(iso).toLocaleDateString();
}

export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

export function seconds(s: number): string {
  return `${s.toFixed(1)} s`;
}

export const DEMO_STATE_LABEL: Record<DemoState, string> = {
  planning: 'Planning',
  draft: 'Draft',
  rehearsing: 'Rehearsing',
  'needs-repair-decision': 'Repair proposed',
  'rehearsal-failed': 'Rehearsal failed',
  rehearsed: 'Rehearsed',
  rendering: 'Rendering',
  rendered: 'Rendered',
  error: 'Error',
};

export const JOB_STATE_LABEL: Record<Job['state'], string> = {
  queued: 'Queued',
  running: 'Running',
  waiting: 'Waiting',
  done: 'Done',
  failed: 'Failed',
  cancelled: 'Cancelled',
};

export function isActive(job: Job): boolean {
  return job.state === 'queued' || job.state === 'running' || job.state === 'waiting';
}

const LOCKED: readonly DemoState[] = ['planning', 'rehearsing', 'needs-repair-decision', 'rendering'];

/** States where a job or a Repair decision owns the Demo; its Plan is read-only in the Studio. */
export function isLockedState(state: DemoState): boolean {
  return LOCKED.includes(state);
}

/** Badge tone: red for failure or correction, green for passed, neutral while running. */
export function stateTone(state: DemoState): 'passed' | 'failed' | 'live' | undefined {
  switch (state) {
    case 'rehearsed':
    case 'rendered':
      return 'passed';
    case 'rehearsal-failed':
    case 'needs-repair-decision':
    case 'error':
      return 'failed';
    case 'planning':
    case 'rehearsing':
    case 'rendering':
      return 'live';
    default:
      return undefined;
  }
}

export function dateTime(iso: string): string {
  return new Date(iso).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}
