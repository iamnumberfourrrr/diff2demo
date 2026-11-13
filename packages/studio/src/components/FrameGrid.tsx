import type { Action, DemoDetail, StepStatus } from '../../shared/api.ts';
import { seconds } from '../lib/format.ts';
import { describeAction } from '../lib/plan.ts';
import { stepStatus } from '../lib/rehearsal.ts';
import { ShotMarks, SheetMarks } from './Marks.tsx';

/** Storyboard: one sheet per Step, with the Setup first when the Plan has Setup Actions.
 *  `selected` is a Step index or -1 for Setup. `data-step` on each sheet is the Step index (-1 for Setup). */
export function FrameGrid({
  demo,
  selected,
  rehearsing,
  onSelect,
}: {
  demo: DemoDetail;
  selected: number;
  rehearsing: boolean;
  onSelect: (step: number) => void;
}) {
  const rehearsal = demo.rehearsal;
  const repairStep = rehearsal?.proposal?.step;
  const setupActions = demo.plan.setup ?? [];
  const setupStatus = rehearsal?.setup;
  const hasSetup = setupActions.length > 0;
  const offset = hasSetup ? 1 : 0;
  return (
    <ol className="frames" aria-label="Storyboard">
      {hasSetup && (
        <li>
          <button
            type="button"
            data-step={-1}
            className={['frame', 'setup-frame', selected === -1 && 'selected', setupStatus === 'failed' && 'failed']
              .filter(Boolean)
              .join(' ')}
            aria-pressed={selected === -1}
            onClick={() => onSelect(-1)}
          >
            <SheetMarks status={setupStatus} repairReady={repairStep === -1} />
            {(setupStatus === 'passed' || setupStatus === 'failed') && (
              <ShotMarks status={setupStatus} rehearsing={rehearsing} index={0} />
            )}
            <span className="frame-head">
              <span className="frame-num">Setup</span>
              <StatusWord status={setupStatus} rehearsing={rehearsing} />
            </span>
            <span className="frame-body">
              <span className="frame-narr">
                {setupActions.length === 1 ? '1 Action, not filmed' : `${setupActions.length} Actions, not filmed`}
              </span>
              <Notation actions={setupActions} />
            </span>
          </button>
        </li>
      )}
      {demo.plan.steps.map((step, i) => {
        const status = stepStatus(rehearsal, i);
        const shot = demo.media.shots[i] ?? null;
        const duration = demo.timeline?.[i]?.duration ?? demo.media.clips[i]?.duration;
        const cls = [
          'frame',
          selected === i && 'selected',
          status === 'not-reached' && 'hatched',
          status === 'failed' && 'failed',
        ]
          .filter(Boolean)
          .join(' ');
        return (
          <li key={i}>
            <button type="button" data-step={i} className={cls} aria-pressed={selected === i} onClick={() => onSelect(i)}>
              <SheetMarks status={status} repairReady={repairStep === i} />
              <span className="frame-head">
                <span className="frame-num">{String(i + 1).padStart(2, '0')}</span>
                <StatusWord status={status} rehearsing={rehearsing} />
                {duration !== undefined && <span className="frame-dur">{seconds(duration)}</span>}
              </span>
              <span className="frame-body">
                <span className="frame-shot">
                  {shot ? <img src={shot} alt="" /> : <span className="frame-empty">No shot yet</span>}
                  <ShotMarks status={status} rehearsing={rehearsing} index={offset + i} />
                </span>
                <span className="frame-narr">{step.narration || 'No Narration'}</span>
                <Notation actions={step.actions} />
              </span>
            </button>
          </li>
        );
      })}
    </ol>
  );
}

export function StatusWord({ status, rehearsing }: { status: StepStatus | undefined; rehearsing: boolean }) {
  const [text, tone] = statusLabel(status, rehearsing);
  return <span className={`frame-status ${tone}`}>{text}</span>;
}

function statusLabel(status: StepStatus | undefined, rehearsing: boolean): [string, string] {
  switch (status) {
    case 'passed':
      return ['Passed', 'ok'];
    case 'repaired':
      return ['Repaired', 'fix'];
    case 'failed':
      return ['Failed', 'bad'];
    case 'running':
      return ['Running', 'live'];
    case 'pending':
      return [rehearsing ? 'Queued' : 'Not rehearsed', 'idle'];
    case 'not-reached':
      return ['Not reached', 'idle'];
    case undefined:
      return ['Not rehearsed', 'idle'];
  }
}

function Notation({ actions }: { actions: Action[] }) {
  if (actions.length === 0) return null;
  return (
    <span className="frame-actions">
      {actions.map((a, k) => (
        <span key={k} className="frame-action">
          {describeAction(a)}
        </span>
      ))}
    </span>
  );
}
