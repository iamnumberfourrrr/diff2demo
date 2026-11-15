import type { Action, DemoDetail } from '../../shared/api.ts';
import { seconds } from '../lib/format.ts';
import { describeAction } from '../lib/plan.ts';
import { FRAME_LABEL, frameState, wasRepaired, type FrameState } from '../lib/run.ts';
import { ShotMarks, SheetMarks } from './Marks.tsx';

/** Storyboard: one sheet per Step, with the Setup first when the Plan has Setup Actions.
 *  `selected` is a Step index or -1 for Setup. `data-step` on each sheet is the Step index (-1 for Setup). */
export function FrameGrid({
  demo,
  selected,
  recording,
  onSelect,
}: {
  demo: DemoDetail;
  selected: number;
  /** A record job holds the Demo: frames show what it does with each Step. */
  recording: boolean;
  onSelect: (step: number) => void;
}) {
  const repairStep = demo.run?.proposal?.step;
  const setupActions = demo.plan.setup ?? [];
  const setupState = frameState(demo, -1, recording);
  const hasSetup = setupActions.length > 0;
  const offset = hasSetup ? 1 : 0;
  return (
    <ol className={recording ? 'frames recording' : 'frames'} aria-label="Storyboard">
      {hasSetup && (
        <li>
          <button
            type="button"
            data-step={-1}
            className={['frame', 'setup-frame', selected === -1 && 'selected', setupState === 'failed' && 'failed']
              .filter(Boolean)
              .join(' ')}
            aria-pressed={selected === -1}
            aria-label={`Setup${setupState !== 'idle' ? `, ${FRAME_LABEL[setupState][0]}` : ''}: ${setupActions.length === 1 ? '1 Action' : `${setupActions.length} Actions`}, not filmed`}
            onClick={() => onSelect(-1)}
          >
            <SheetMarks state={setupState} repairReady={repairStep === -1} />
            <ShotMarks state={setupState} index={0} />
            <span className="frame-head">
              <span className="frame-num">Setup</span>
              {setupState !== 'idle' && <StatusWord state={setupState} />}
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
        const state = frameState(demo, i, recording);
        const shot = demo.media.shots[i] ?? null;
        const duration = demo.timeline?.[i]?.duration ?? demo.media.clips[i]?.duration;
        const cls = [
          'frame',
          selected === i && 'selected',
          state === 'not-reached' && 'hatched',
          state === 'failed' && 'failed',
        ]
          .filter(Boolean)
          .join(' ');
        return (
          <li key={i}>
            {/* A short name ("Step 3, Filmed, 4.2 s: …") instead of every visible word run together. */}
            <button
              type="button"
              data-step={i}
              className={cls}
              aria-pressed={selected === i}
              aria-label={`Step ${i + 1}, ${FRAME_LABEL[state][0]}${duration !== undefined ? `, ${seconds(duration)}` : ''}: ${step.narration || 'No Narration'}`}
              onClick={() => onSelect(i)}
            >
              <SheetMarks state={state} repairReady={repairStep === i} />
              <span className="frame-head">
                <span className="frame-num">{String(i + 1).padStart(2, '0')}</span>
                <StatusWord state={state} />
                {duration !== undefined && <span className="frame-dur">{seconds(duration)}</span>}
              </span>
              <span className="frame-body">
                <span className="frame-shot">
                  {shot ? <img src={shot} alt="" loading="lazy" decoding="async" /> : <span className="frame-empty">Not filmed yet</span>}
                  <ShotMarks state={state} repaired={wasRepaired(demo.run, i)} index={offset + i} />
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

export function StatusWord({ state }: { state: FrameState }) {
  const [text, tone] = FRAME_LABEL[state];
  return <span className={`frame-status ${tone}`}>{text}</span>;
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
