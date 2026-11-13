import { useState } from 'react';
import { ArrowDown, ArrowUp, Clapperboard, ListEnd, Mic, Trash2 } from 'lucide-react';
import type { DemoDetail, Plan } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { putJob, refreshDemo } from '../api/store.ts';
import { ago, seconds } from '../lib/format.ts';
import { addStep, moveStep, removeStep } from '../lib/plan.ts';
import { frameState } from '../lib/run.ts';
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
  recording,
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
  /** Plan changes not yet saved: voice and recording read the saved Plan. */
  unsaved: boolean;
  /** A record job holds the Demo: the Step shows what it does with it. */
  recording: boolean;
  pickBlocked?: string;
  edit: (change: (p: Plan) => Plan) => void;
  onSelectAction: (action: number) => void;
  onPick: (action: number, field: 'selector' | 'to') => void;
  /** Called after a Step is added, removed or moved so the selection can follow it. */
  onStepsChanged: (step: number) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [voiceBusy, setVoiceBusy] = useState(false);
  const [recordBusy, setRecordBusy] = useState(false);
  const isStep = step >= 0;
  const count = plan.steps.length;
  const stepNarration = plan.steps[step]?.narration ?? '';
  const clip = isStep ? (demo.media.clips[step] ?? null) : null;
  const clipStale = clip !== null && clip.narration !== stepNarration;
  const state = frameState(demo, step, recording);
  const take = isStep ? (demo.media.takes[step] ?? null) : null;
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

  /** Films Steps `from`..`to` into Takes (one job; the Steps before `from` are replayed unfilmed). */
  async function record(from: number, to: number): Promise<void> {
    setRecordBusy(true);
    setError(null);
    try {
      putJob(await api.record(demo.id, Array.from({ length: to - from + 1 }, (_, k) => from + k)));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setRecordBusy(false);
    }
  }

  return (
    <section className="inspector" aria-label={isStep ? `Step ${step + 1}` : 'Setup'}>
      <header className="inspector-head">
        <h2 className="inspector-title">{isStep ? `Step ${String(step + 1).padStart(2, '0')}` : 'Setup'}</h2>
        <StatusWord state={state} />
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

      {isStep && (
        <div className="take">
          <div className="voice-head">
            <h3>Take</h3>
            <div className="take-tools">
              <button
                type="button"
                className="btn small"
                disabled={locked || unsaved || recordBusy}
                title={unsaved ? 'Save the Plan first.' : undefined}
                onClick={() => void record(step, step)}
              >
                <Clapperboard size={16} strokeWidth={1.75} aria-hidden="true" />
                {take ? 'Film again' : 'Film this Step'}
              </button>
              {step < count - 1 && (
                <button
                  type="button"
                  className="btn small"
                  disabled={locked || unsaved || recordBusy}
                  title={unsaved ? 'Save the Plan first.' : `Films Steps ${step + 1} to ${count} in one go`}
                  onClick={() => void record(step, count - 1)}
                >
                  <ListEnd size={16} strokeWidth={1.75} aria-hidden="true" /> From here to the end
                </button>
              )}
            </div>
          </div>
          {take ? (
            <>
              <video controls src={take.url} preload="metadata" className="take-video" />
              <p className="muted">
                {seconds(take.length)} · filmed {ago(take.recordedAt)}
                {take.status === 'stale' && ` · ${take.reason ?? 'the Step changed since'}: film it again before Render`}
                {take.status === 'fresh' && take.drifted && ' · an earlier Step or the Setup changed since; check that it still follows on'}
              </p>
            </>
          ) : (
            <p className="muted">
              Not filmed yet. Steps before it are replayed unfilmed to reach where it starts; a failing Step is never filmed.
            </p>
          )}
        </div>
      )}

      {isStep && shot && (
        <GuideShot
          viewport={demo.viewport}
          shot={shot}
          actions={plan.steps[step]?.actions ?? []}
          selected={action}
          failed={failedAction}
          onSelect={onSelectAction}
        />
      )}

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
