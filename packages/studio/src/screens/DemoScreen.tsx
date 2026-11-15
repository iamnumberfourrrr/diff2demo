import { useEffect, useState } from 'react';
import { ArrowLeft, Clapperboard, Film, PanelRightOpen, X } from 'lucide-react';
import { SegmentedControl, SegmentedControlIndicator, SegmentedControlItem } from '@ui-sdk/react/segmented-control';
import type { DemoDetail, Job } from '../../shared/api.ts';
import { usePlanEditor } from '../api/planEditor.ts';
import { api, errorText } from '../api/client.ts';
import { dropDemo, putDemo, putJob, useDemo, useJobs, useProject } from '../api/store.ts';
import { FrameGrid } from '../components/FrameGrid.tsx';
import { LiveStage, type Retarget } from '../components/live/LiveStage.tsx';
import { StatusDot } from '../components/Marks.tsx';
import { StepPane } from '../components/StepPane.tsx';
import { TopBar } from '../components/TopBar.tsx';
import { DEMO_STATE_LABEL, isActive, isLockedState, seconds, stateTone } from '../lib/format.ts';
import { activeFailure, frameState, unfilmed } from '../lib/run.ts';
import { useStoredFlag } from '../lib/stored.ts';
import { projectHref } from '../router.ts';

export function DemoScreen({ demoId }: { demoId: string }) {
  const { demo, error } = useDemo(demoId);
  if (demo) return <DemoView key={demo.id} demo={demo} />;
  return (
    <div className="screen demo">
      <a className="back" href="#/">
        <ArrowLeft size={16} strokeWidth={1.75} aria-hidden="true" /> Projects
      </a>
      {error ? (
        <div className="empty error">
          <strong>This Demo could not be loaded.</strong>
          <p>{error.message}</p>
        </div>
      ) : (
        <div className="demo-loading skeleton" aria-label="Loading the Demo" />
      )}
    </div>
  );
}

function DemoView({ demo }: { demo: DemoDetail }) {
  const { plan, status, failure, edit } = usePlanEditor(demo);
  const { jobs } = useJobs();
  const { project } = useProject(demo.projectId);
  const failureNow = activeFailure(demo.run);
  const failedStep = failureNow?.step ?? demo.run?.proposal?.step;
  const [step, setStep] = useState(() => failedStep ?? 0);
  const [action, setAction] = useState<number | undefined>(undefined);
  const [retarget, setRetarget] = useState<Retarget | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [deciding, setDeciding] = useState(false);
  const [storyboard, setStoryboard] = useStoredFlag(`diff2demo.demo.${demo.id}.storyboard`, () => false);
  const [paneOpen, setPaneOpen] = useStoredFlag('diff2demo.stepPane.open', () => true);

  const job = jobs?.find((j) => j.demoId === demo.id && isActive(j));
  const busy = job !== undefined;
  const unsaved = status !== 'clean';
  const locked = busy || isLockedState(demo.state);
  const steps = plan.steps;
  const firstIndex = (plan.setup ?? []).length > 0 ? -1 : 0;
  // A Plan with no Steps yet still has a "Step 1" for Pick and Teach to write into (they create it); Setup only when chosen.
  const current = steps.length === 0 ? (step < 0 && firstIndex < 0 ? -1 : 0) : Math.min(step, steps.length - 1);

  // Saved Takes, not the live run: what Render would join right now.
  const takeStates = demo.plan.steps.map((_, i) => frameState(demo, i, false));
  const filmed = takeStates.filter((s) => s === 'fresh' || s === 'drifted').length;
  const changed = takeStates.filter((s) => s === 'stale').length;
  const notFilmed = takeStates.length - filmed - changed;
  const toFilm = unfilmed(demo);
  const recording = job?.kind === 'record';
  const durations = steps.map((_, i) => demo.timeline?.[i]?.duration ?? demo.media.clips[i]?.duration);
  const total = durations.every((d) => d !== undefined) ? durations.reduce<number>((sum, d) => sum + (d ?? 0), 0) : undefined;
  const planner = demo.settings.planner?.provider;
  // A Blank Demo was written by hand: no planner to credit.
  const meta = [`${steps.length} ${steps.length === 1 ? 'Step' : 'Steps'}`, total !== undefined ? seconds(total) : undefined, planner && (demo.change || demo.brief) ? `planned by ${planner}` : undefined]
    .filter(Boolean)
    .join(' · ');
  const canRender = demo.state === 'recorded' || demo.state === 'rendered';
  const filmTargets = toFilm.length ? toFilm : steps.map((_, i) => i);
  const silent = filmTargets.filter((i) => !steps[i]?.narration.trim());
  const filmBlocked = unsaved ? 'Save the Plan first.' : silent.length ? `Step ${silent.map((i) => i + 1).join(', ')} needs Narration first.` : undefined;

  function selectStep(s: number): void {
    setStep(s);
    setAction(undefined);
  }

  useEffect(() => {
    function onKey(e: KeyboardEvent): void {
      if (retarget || e.metaKey || e.ctrlKey || e.altKey) return;
      const t = e.target;
      if (t instanceof HTMLElement && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName) || t.closest('.live-surface'))) return;
      const down = e.key === 'j' || e.key === 'ArrowDown';
      const up = e.key === 'k' || e.key === 'ArrowUp';
      if ((!down && !up) || steps.length === 0) return;
      const next = Math.min(Math.max(current + (down ? 1 : -1), firstIndex), steps.length - 1);
      if (next === current) return;
      e.preventDefault();
      selectStep(next);
    }
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [retarget, current, steps.length, firstIndex]);

  async function run(fn: () => Promise<Job>): Promise<void> {
    setError(null);
    try {
      putJob(await fn());
    } catch (e) {
      setError(errorText(e));
    }
  }

  async function decide(accept: boolean): Promise<void> {
    setDeciding(true);
    setError(null);
    try {
      putDemo(await api.decideRepair(demo.id, accept));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setDeciding(false);
    }
  }

  async function remove(): Promise<void> {
    if (!window.confirm(`Delete "${demo.title}" and its files? This cannot be undone.`)) return;
    setError(null);
    try {
      await api.removeDemo(demo.id);
      dropDemo(demo.id);
      window.location.hash = projectHref(demo.projectId);
    } catch (e) {
      setError(errorText(e));
    }
  }

  const viewDemo: DemoDetail = { ...demo, plan };
  const failureWhere = failedStep === undefined ? '' : failedStep < 0 ? 'Setup' : `Step ${failedStep + 1}`;

  const crumb = (
    <>
      <span>{project?.name ?? 'Project'}</span>
      {demo.change && (
        <>
          <span className="crumb-sep" aria-hidden="true">/</span>
          <code className="sha-chip">
            {demo.change.uncommitted ? 'uncommitted' : demo.change.shas.length === 1 ? demo.change.shas[0]?.slice(0, 7) : `${demo.change.shas.length} commits`}
          </code>
          <span className="crumb-subject">{demo.change.subject}</span>
        </>
      )}
      {demo.brief && (
        <>
          <span className="crumb-sep" aria-hidden="true">/</span>
          <code className="sha-chip">Brief</code>
          <span className="crumb-subject" title={demo.brief}>{demo.brief}</span>
        </>
      )}
    </>
  );

  const actions = (
    <>
      {!canRender && steps.length > 0 && (
        <span className="render-note">{toFilm.length === 1 ? '1 Step' : `${toFilm.length} Steps`} still to film before Render.</span>
      )}
      <button
        type="button"
        className="btn"
        disabled={locked || steps.length === 0 || filmBlocked !== undefined}
        title={filmBlocked ?? (toFilm.length ? 'Films every Step without a current Take; the others are replayed unfilmed' : 'Films every Step again')}
        onClick={() => void run(() => api.record(demo.id, toFilm.length ? undefined : steps.map((_, i) => i)))}
      >
        <Clapperboard size={16} strokeWidth={1.75} aria-hidden="true" />
        <span className="btn-text">{toFilm.length === 0 ? 'Film every Step again' : toFilm.length === steps.length ? 'Film every Step' : `Film ${toFilm.length} ${toFilm.length === 1 ? 'Step' : 'Steps'}`}</span>
      </button>
      <button type="button" className="btn primary" disabled={!canRender || locked || unsaved} onClick={() => void run(() => api.render(demo.id))}>
        <Film size={16} strokeWidth={1.75} aria-hidden="true" /> <span className="btn-text">{demo.state === 'rendered' ? 'Render again' : 'Render'}</span>
      </button>
    </>
  );

  return (
    <div className="screen">
      <TopBar active="demo" demoId={demo.id} crumb={crumb} actions={actions} />
      <main tabIndex={-1} className={paneOpen ? 'demo-work' : 'demo-work pane-closed'}>
        <div className="demo-center">
          <header className="demo-head">
            <div className="demo-heading">
              <h1>
                {demo.title} <span className={`badge ${stateTone(demo.state) ?? ''}`}>{DEMO_STATE_LABEL[demo.state]}</span>
              </h1>
              {meta && <p className="demo-meta">{meta}</p>}
            </div>
            {steps.length > 0 && (
              <p className="tally" aria-label="Takes">
                <span className="tally-passed"><StatusDot filled />{filmed} filmed</span>
                {changed > 0 && <span className="tally-changed"><StatusDot filled />{changed} changed</span>}
                <span className="tally-idle"><StatusDot />{notFilmed} not filmed</span>
              </p>
            )}
            <SegmentedControl
              className="view-switch"
              aria-label="Show"
              value={storyboard ? 'storyboard' : 'live'}
              onValueChange={(v) => { if (v) setStoryboard(v === 'storyboard'); }}
            >
              <SegmentedControlIndicator className="view-switch-indicator" />
              <SegmentedControlItem value="live" className="view-switch-item">Live Page</SegmentedControlItem>
              <SegmentedControlItem value="storyboard" className="view-switch-item">Storyboard</SegmentedControlItem>
            </SegmentedControl>
          </header>

          {failedStep !== undefined && (
            <div className="banner failure" role="alert">
              <strong>{failureWhere} could not be filmed.</strong>
              {failureNow ? <code className="failure-error">{failureNow.error}</code> : <span />}
              <button type="button" className="btn" onClick={() => { selectStep(failedStep); setPaneOpen(true); }}>
                {demo.run?.proposal ? 'Review Repair' : `Show ${failureWhere}`}
              </button>
            </div>
          )}
          {demo.state === 'error' && demo.error && (
            <div className="banner" role="alert"><div><strong>The last job failed.</strong><p>{demo.error}</p></div></div>
          )}
          {failure && (
            <div className="banner" role="alert">
              <div>
                <strong>The Plan was not saved.</strong>
                <p>{failure.message}</p>
                {failure.details.length > 0 && <ul>{failure.details.map((d) => <li key={d}>{d}</li>)}</ul>}
              </div>
            </div>
          )}
          {error && (
            <div className="banner" role="alert">
              <div><strong>That did not work.</strong><p>{error}</p></div>
              <button type="button" className="icon-btn" aria-label="Dismiss" onClick={() => setError(null)}>
                <X size={16} strokeWidth={1.75} aria-hidden="true" />
              </button>
            </div>
          )}

          <div className={storyboard ? 'center-view hidden' : 'center-view'}>
            <LiveStage
              demo={viewDemo}
              plan={plan}
              edit={edit}
              step={current}
              onSelectStep={selectStep}
              locked={locked}
              retarget={retarget}
              onRetargetDone={() => setRetarget(null)}
              visible={!storyboard}
            />
          </div>
          {storyboard && (
            <div className="center-view storyboard">
              <FrameGrid demo={viewDemo} selected={current} recording={recording} onSelect={selectStep} />
            </div>
          )}
        </div>

        {paneOpen ? (
          <StepPane
            demo={viewDemo}
            plan={plan}
            edit={edit}
            current={current}
            action={action}
            failedAction={failureNow?.step === current ? failureNow.action : undefined}
            locked={locked}
            unsaved={unsaved}
            recording={recording}
            projectProfile={project?.config?.authProfile}
            deciding={deciding}
            onSelect={selectStep}
            onSelectAction={setAction}
            onPick={(s, a, field) => {
              setRetarget({ step: s, action: a, field });
              setStoryboard(false);
            }}
            onDecide={(accept) => void decide(accept)}
            onDelete={() => void remove()}
            onCollapse={() => setPaneOpen(false)}
            onError={setError}
          />
        ) : (
          <nav className="step-rail" aria-label="Steps">
            <button type="button" className="icon-btn" aria-label="Open the Step pane" onClick={() => setPaneOpen(true)}>
              <PanelRightOpen size={16} strokeWidth={1.75} aria-hidden="true" />
            </button>
            {(plan.setup ?? []).length > 0 && (
              <button type="button" className={current === -1 ? 'rail-step current' : 'rail-step'} onClick={() => { selectStep(-1); setPaneOpen(true); }}>S</button>
            )}
            {steps.map((s, i) => (
              <button
                key={i}
                type="button"
                className={['rail-step', current === i && 'current', !s.narration.trim() && 'needs'].filter(Boolean).join(' ')}
                aria-label={`Step ${i + 1}`}
                onClick={() => { selectStep(i); setPaneOpen(true); }}
              >
                {i + 1}
              </button>
            ))}
          </nav>
        )}
      </main>
    </div>
  );
}
