import { useId, useState } from 'react';
import { ArrowDown, ArrowUp, Clapperboard, ListEnd, Mic, Sparkles, Trash2 } from 'lucide-react';
import type { DemoDetail, Plan } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { putJob, refreshDemo } from '../api/store.ts';
import { ago, seconds } from '../lib/format.ts';
import { actionsOf, moveStep, removeStep, setActions, setNarration } from '../lib/plan.ts';
import { ActionList } from './ActionList.tsx';
import { GuideShot } from './GuideShot.tsx';

/** One Step opened in the Step pane: Narration, voice, Take, Guide shot, then its Actions. Step -1 is the Setup. */
export function StepDetail({
  demo,
  plan,
  step,
  action,
  failedAction,
  locked,
  unsaved,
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
  /** A job holds the Demo or a Repair waits for a decision. */
  locked: boolean;
  /** Plan changes not yet saved: voice and filming read the saved Plan. */
  unsaved: boolean;
  edit: (change: (p: Plan) => Plan) => void;
  onSelectAction: (action: number) => void;
  /** "Pick on page": re-target an Action on the Live Page. */
  onPick: (action: number, field: 'selector' | 'to') => void;
  /** Called after a Step is removed or moved so the selection can follow it. */
  onStepsChanged: (step: number) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<'voice' | 'record' | 'draft' | null>(null);
  const isStep = step >= 0;
  const count = plan.steps.length;
  const narration = plan.steps[step]?.narration ?? '';
  const clip = isStep ? (demo.media.clips[step] ?? null) : null;
  const clipStale = clip !== null && clip.narration !== narration;
  const take = isStep ? (demo.media.takes[step] ?? null) : null;
  const shot = isStep ? (demo.media.shots[step] ?? null) : null;
  const silent = isStep && narration.trim() === '';
  const filmBlocked = unsaved ? 'Save the Plan first.' : silent ? 'Write or draft the Narration first.' : undefined;

  async function run(what: 'voice' | 'record' | 'draft', fn: () => Promise<void>): Promise<void> {
    setBusy(what);
    setError(null);
    try {
      await fn();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  }

  /** Films Steps `from`..`to` into Takes (one job; the Steps before `from` are replayed unfilmed). */
  const record = (from: number, to: number) =>
    run('record', async () => putJob(await api.record(demo.id, Array.from({ length: to - from + 1 }, (_, k) => from + k))));

  const draft = () => run('draft', async () => {
    const { narrations } = await api.draftNarration(demo.id, plan, [step]);
    for (const n of narrations) edit((p) => setNarration(p, n.step, n.text));
  });

  const narrationId = useId();

  return (
    <section className="step-detail" aria-label={isStep ? `Step ${step + 1}` : 'Setup'}>
      {error && (
        <div className="banner" role="alert">
          <div>
            <strong>That did not work.</strong>
            <p>{error}</p>
          </div>
        </div>
      )}

      {isStep && (
        <div className="narration-block">
          {/* The Step's move and remove tools share the Narration label's row instead of taking a row of their own. */}
          <div className="narration-head">
            <label className="field-label" htmlFor={narrationId}>
              Narration {silent && <em className="needs">needs a line</em>}
            </label>
            <div className="step-tools">
              <button type="button" className="icon-btn" aria-label={`Move Step ${step + 1} up`} disabled={locked || step === 0}
                onClick={() => { edit((p) => moveStep(p, step, -1)); onStepsChanged(step - 1); }}>
                <ArrowUp size={16} strokeWidth={1.75} aria-hidden="true" />
              </button>
              <button type="button" className="icon-btn" aria-label={`Move Step ${step + 1} down`} disabled={locked || step === count - 1}
                onClick={() => { edit((p) => moveStep(p, step, 1)); onStepsChanged(step + 1); }}>
                <ArrowDown size={16} strokeWidth={1.75} aria-hidden="true" />
              </button>
              <button type="button" className="icon-btn danger" aria-label={`Remove Step ${step + 1}`} disabled={locked}
                onClick={() => { edit((p) => removeStep(p, step)); onStepsChanged(Math.min(step, count - 2)); }}>
                <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" />
              </button>
            </div>
          </div>
          <textarea
            id={narrationId}
            className="textarea"
            value={narration}
            disabled={locked}
            placeholder="What the voice says while this Step plays"
            onChange={(e) => edit((p) => setNarration(p, step, e.target.value))}
          />
          <button type="button" className="btn small" disabled={locked || busy !== null || !demo.settings.planner}
            title={demo.settings.planner ? 'The planner writes one line from this Step\'s Actions' : 'No planner is set up: add a key or install claude'}
            onClick={() => void draft()}>
            <Sparkles size={16} strokeWidth={1.75} aria-hidden="true" /> {busy === 'draft' ? 'Drafting…' : 'Draft Narration'}
          </button>
        </div>
      )}

      {isStep && (
        <div className="voice">
          <div className="voice-head">
            <h4>Narration audio</h4>
            <button type="button" className="btn small" disabled={locked || unsaved || busy !== null || silent}
              onClick={() => void run('voice', async () => { await api.synthesizeVoice(demo.id, step); await refreshDemo(demo.id); })}>
              <Mic size={16} strokeWidth={1.75} aria-hidden="true" />
              {clip ? 'Synthesize again' : 'Synthesize'}
            </button>
          </div>
          {clip ? (
            <>
              <audio controls src={clip.url} preload="none" />
              <p className="muted">{clip.duration.toFixed(1)} s{clipStale ? ' · stale: the Narration changed since this clip' : ''}</p>
            </>
          ) : (
            <p className="muted">No audio yet for this Narration.</p>
          )}
        </div>
      )}

      {isStep && (
        <div className="take">
          <div className="voice-head">
            <h4>Take</h4>
            <div className="take-tools">
              <button type="button" className="btn small" disabled={locked || busy !== null || filmBlocked !== undefined} title={filmBlocked}
                onClick={() => void record(step, step)}>
                <Clapperboard size={16} strokeWidth={1.75} aria-hidden="true" />
                {take ? 'Film again' : 'Film this Step'}
              </button>
              {step < count - 1 && (
                <button type="button" className="btn small" disabled={locked || busy !== null || filmBlocked !== undefined}
                  title={filmBlocked ?? `Films Steps ${step + 1} to ${count} in one go`} onClick={() => void record(step, count - 1)}>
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
            <p className="muted">Not filmed yet. Steps before it are replayed unfilmed to reach where it starts; a failing Step is never filmed.</p>
          )}
        </div>
      )}

      {isStep && shot && (
        <GuideShot viewport={demo.viewport} shot={shot} actions={plan.steps[step]?.actions ?? []} selected={action} failed={failedAction} onSelect={onSelectAction} />
      )}

      <ActionList
        actions={actionsOf(plan, step)}
        locked={locked}
        selected={action}
        failed={failedAction}
        onSelect={onSelectAction}
        onChange={(next) => edit((p) => setActions(p, step, next))}
        onPick={onPick}
      />

      {!isStep && <p className="muted">The Setup runs before filming and is never narrated or shown.</p>}
    </section>
  );
}
