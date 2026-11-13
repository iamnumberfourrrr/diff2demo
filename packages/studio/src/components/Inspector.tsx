import { useState } from 'react';
import { ArrowDown, ArrowUp, Mic, RefreshCw, Trash2 } from 'lucide-react';
import type { DemoDetail, Job, Plan } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { putJob, refreshDemo } from '../api/store.ts';
import { seconds } from '../lib/format.ts';
import { addStep, moveStep, removeStep } from '../lib/plan.ts';
import { stepStatus } from '../lib/rehearsal.ts';
import { GuideShot } from './GuideShot.tsx';
import { NarrationField, StepActions } from './StepEditor.tsx';
import { StatusWord } from './FrameGrid.tsx';

/** Order: Narration, voice, Guide shot, then the Actions. */
export function Inspector({
  demo,
  plan,
  step,
  action,
  failedAction,
  locked,
  unsaved,
  rehearsing,
  pickBlocked,
  edit,
  onSelectAction,
  onPick,
  onStepsChanged,
}: {
  demo: DemoDetail;
  plan: Plan;
  step: number;
  action?: number;
  failedAction?: number;
  /** Editing is frozen: a job holds the Demo or the Plan is not saved yet. */
  locked: boolean;
  /** Plan changes not yet saved: voice and re-record read the saved Plan. */
  unsaved: boolean;
  /** A Rehearsal job is running, so queued Steps read as Queued. */
  rehearsing: boolean;
  pickBlocked?: string;
  edit: (change: (p: Plan) => Plan) => void;
  onSelectAction: (action: number) => void;
  onPick: (action: number, field: 'selector' | 'to') => void;
  /** Called after a Step is added, removed or moved so the selection can follow it. */
  onStepsChanged: (step: number) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [voiceBusy, setVoiceBusy] = useState(false);
  const [rerecordBusy, setRerecordBusy] = useState(false);
  const isStep = step >= 0;
  const count = plan.steps.length;
  const stepNarration = plan.steps[step]?.narration ?? '';
  const clip = isStep ? (demo.media.clips[step] ?? null) : null;
  const clipStale = clip !== null && clip.narration !== stepNarration;
  const status = isStep ? stepStatus(demo.rehearsal, step) : demo.rehearsal?.setup;
  const duration = isStep ? (demo.timeline?.[step]?.duration ?? demo.media.clips[step]?.duration) : undefined;
  const movable = !locked && isStep;
  const shot = isStep ? (demo.media.shots[step] ?? null) : null;

  async function synthesize(): Promise<void> {
    setVoiceBusy(true);
    setError(null);
    try {
      await api.synthesizeVoice(demo.id, step);
      await refreshDemo(demo.id);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setVoiceBusy(false);
    }
  }

  async function rerecord(): Promise<void> {
    setRerecordBusy(true);
    setError(null);
    try {
      const job: Job = await api.rerecordStep(demo.id, step);
      putJob(job);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setRerecordBusy(false);
    }
  }

  return (
    <section className="inspector" aria-label={isStep ? `Step ${step + 1}` : 'Setup'}>
      <header className="inspector-head">
        <h2 className="inspector-title">{isStep ? `Step ${String(step + 1).padStart(2, '0')}` : 'Setup'}</h2>
        <StatusWord status={status} rehearsing={rehearsing} />
        {duration !== undefined && <span className="inspector-dur">{seconds(duration)}</span>}
        {isStep && (
          <div className="inspector-tools">
            <button
              type="button"
              className="icon-btn"
              aria-label={`Move Step ${step + 1} up`}
              disabled={!movable || step === 0}
              onClick={() => {
                edit((p) => moveStep(p, step, -1));
                onStepsChanged(step - 1);
              }}
            >
              <ArrowUp size={16} strokeWidth={1.75} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="icon-btn"
              aria-label={`Move Step ${step + 1} down`}
              disabled={!movable || step === count - 1}
              onClick={() => {
                edit((p) => moveStep(p, step, 1));
                onStepsChanged(step + 1);
              }}
            >
              <ArrowDown size={16} strokeWidth={1.75} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="icon-btn danger"
              aria-label={`Remove Step ${step + 1}`}
              disabled={!movable}
              onClick={() => {
                edit((p) => removeStep(p, step));
                onStepsChanged(Math.min(step, count - 2));
              }}
            >
              <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" />
            </button>
          </div>
        )}
      </header>

      {error && (
        <div className="banner" role="alert">
          <div>
            <strong>That did not work.</strong>
            <p>{error}</p>
          </div>
        </div>
      )}

      {isStep && <NarrationField plan={plan} step={step} locked={locked} edit={edit} />}

      {isStep && (
        <div className="voice">
          <div className="voice-head">
            <h3>Narration audio</h3>
            <button
              type="button"
              className="btn small"
              disabled={locked || unsaved || voiceBusy || stepNarration.trim() === ''}
              onClick={() => void synthesize()}
            >
              <Mic size={16} strokeWidth={1.75} aria-hidden="true" />
              {clip ? 'Synthesize again' : 'Synthesize'}
            </button>
          </div>
          {clip ? (
            <>
              <audio controls src={clip.url} preload="none" />
              <p className="muted">
                {clip.duration.toFixed(1)} s{clipStale ? ' · stale: the Narration changed since this clip' : ''}
              </p>
            </>
          ) : (
            <p className="muted">No audio yet for this Narration.</p>
          )}
        </div>
      )}

      {isStep &&
        (shot ? (
          <GuideShot
            viewport={demo.viewport}
            shot={shot}
            actions={plan.steps[step]?.actions ?? []}
            selected={action}
            failed={failedAction}
            onSelect={onSelectAction}
          />
        ) : (
          <p className="guide-note muted">No Guide shot yet. Rehearse the Demo to capture one.</p>
        ))}

      <StepActions
        plan={plan}
        step={step}
        locked={locked}
        pickBlocked={pickBlocked}
        action={action}
        failedAction={failedAction}
        edit={edit}
        onSelectAction={onSelectAction}
        onPick={onPick}
      />

      {isStep && demo.state === 'rendered' && (
        <div className="rerecord">
          <p className="muted">Re-record re-films only this Step. The other Steps stay as they are.</p>
          <button type="button" className="btn" disabled={locked || unsaved || rerecordBusy} onClick={() => void rerecord()}>
            <RefreshCw size={16} strokeWidth={1.75} aria-hidden="true" /> Re-record this Step
          </button>
        </div>
      )}

      {!isStep && <p className="muted">The Setup runs before filming and is never narrated or shown.</p>}
      {isStep && (
        <button
          type="button"
          className="btn small add-step"
          disabled={locked}
          onClick={() => {
            edit(addStep);
            onStepsChanged(count);
          }}
        >
          Add a Step at the end
        </button>
      )}
    </section>
  );
}
