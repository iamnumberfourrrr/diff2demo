import { useEffect, useRef, useState } from 'react';
import { ArrowLeft, ChevronLeft, ChevronRight, Clapperboard, Film, MoreHorizontal, Trash2, X } from 'lucide-react';
import type { AuthProfileInfo, DemoDetail, Job } from '../../shared/api.ts';
import { usePlanEditor } from '../api/planEditor.ts';
import { api, errorText } from '../api/client.ts';
import { dropDemo, putDemo, putJob, useDemo, useJobs, useProject } from '../api/store.ts';
import { FrameGrid } from '../components/FrameGrid.tsx';
import { Inspector } from '../components/Inspector.tsx';
import { OutputsTab } from '../components/OutputsTab.tsx';
import { Picker } from '../components/Picker.tsx';
import { RepairCard } from '../components/RepairCard.tsx';
import { StatusDot } from '../components/Marks.tsx';
import { TopBar } from '../components/TopBar.tsx';
import { DEMO_STATE_LABEL, isActive, isLockedState, seconds, stateTone } from '../lib/format.ts';
import { activeFailure, frameState, unfilmed } from '../lib/run.ts';

interface PickTarget {
  step: number;
  action: number;
  field: 'selector' | 'to';
}

export function DemoScreen({ demoId }: { demoId: string }) {
  const { demo, error } = useDemo(demoId);
  if (demo) return <DemoView demo={demo} />;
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
  const [step, setStep] = useState(
    () => failedStep ?? (demo.plan.steps.length > 0 ? 0 : -1),
  );
  const [action, setAction] = useState<number | undefined>(undefined);
  const [pick, setPick] = useState<PickTarget | null>(null);
  const [tab, setTab] = useState<'plan' | 'outputs'>('plan');
  const [error, setError] = useState<string | null>(null);
  const [deciding, setDeciding] = useState(false);
  const [profiles, setProfiles] = useState<AuthProfileInfo[] | null>(null);
  const [profileBusy, setProfileBusy] = useState(false);
  const mainRef = useRef<HTMLDivElement>(null);

  const job = jobs?.find((j) => j.demoId === demo.id && isActive(j));
  const busy = job !== undefined;
  const unsaved = status !== 'clean';
  const locked = busy || isLockedState(demo.state);
  const steps = plan.steps;
  // The Setup sheet exists only when the Plan has Setup Actions; otherwise the first selectable index is 0.
  const firstIndex = (plan.setup ?? []).length > 0 ? -1 : 0;
  const current = steps.length === 0 ? -1 : Math.min(step, steps.length - 1);
  const pickBlocked = busy
    ? 'A job is running on this Demo.'
    : isLockedState(demo.state)
      ? 'Decide the Repair first.'
      : unsaved
        ? 'Save the Plan first.'
        : undefined;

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
  const meta = [
    `${steps.length} ${steps.length === 1 ? 'Step' : 'Steps'}`,
    total !== undefined ? seconds(total) : undefined,
    planner ? `planned by ${planner}` : undefined,
  ]
    .filter(Boolean)
    .join(' · ');
  const canRender = demo.state === 'recorded' || demo.state === 'rendered';
  const projectProfile = project?.config?.authProfile;
  // "" selects the project default. The effective profile equals the project's when the Demo sets none.
  const profileValue = demo.settings.authProfile === undefined || demo.settings.authProfile === projectProfile
    ? ''
    : demo.settings.authProfile;

  function selectStep(s: number): void {
    setStep(s);
    setAction(undefined);
  }

  function revealSheet(s: number): void {
    mainRef.current?.querySelector<HTMLElement>(`[data-step="${s}"]`)?.scrollIntoView({ block: 'nearest' });
  }

  function reviewRepair(): void {
    if (failedStep === undefined) return;
    selectStep(failedStep);
    revealSheet(failedStep);
    document.getElementById('repair-title')?.focus();
  }

  useEffect(() => {
    // Once, on mount: a Step that could not be filmed opens with its sheet in view. Guide shots that finish
    // loading afterwards grow the sheets, so reveal again when the last one settles.
    if (failedStep === undefined) return;
    revealSheet(failedStep);
    const pending = [...(mainRef.current?.querySelectorAll('img') ?? [])].filter((img) => !img.complete);
    let left = pending.length;
    const settle = () => { if (--left === 0) revealSheet(failedStep); };
    for (const img of pending) {
      img.addEventListener('load', settle, { once: true });
      img.addEventListener('error', settle, { once: true });
    }
  }, []);

  useEffect(() => {
    let live = true;
    api.authProfiles().then(
      (list) => {
        if (live) setProfiles(list);
      },
      (e: unknown) => {
        if (live) setError(errorText(e));
      },
    );
    return () => {
      live = false;
    };
  }, []);

  useEffect(() => {
    function onKey(e: KeyboardEvent): void {
      if (pick || e.metaKey || e.ctrlKey || e.altKey) return;
      const t = e.target;
      if (t instanceof HTMLElement && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName))) return;
      const down = e.key === 'j' || e.key === 'ArrowDown';
      const up = e.key === 'k' || e.key === 'ArrowUp';
      if (!down && !up) return;
      if (steps.length === 0) return;
      const next = Math.min(Math.max(current + (down ? 1 : -1), firstIndex), steps.length - 1);
      if (next === current) return;
      e.preventDefault();
      selectStep(next);
    }
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [pick, current, steps.length, firstIndex]);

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

  async function chooseProfile(value: string): Promise<void> {
    setProfileBusy(true);
    setError(null);
    try {
      putDemo(await api.setAuthProfile(demo.id, value === '' ? null : value));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setProfileBusy(false);
    }
  }

  async function remove(): Promise<void> {
    if (!window.confirm(`Delete "${demo.title}" and its files? This cannot be undone.`)) return;
    setError(null);
    try {
      await api.removeDemo(demo.id);
      dropDemo(demo.id);
      window.location.hash = '#/';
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
          <code className="sha-chip">{demo.change.shas.length === 1 ? demo.change.shas[0]?.slice(0, 7) : `${demo.change.shas.length} commits`}</code>
          <span className="crumb-subject">{demo.change.subject}</span>
        </>
      )}
    </>
  );

  const actions = (
    <>
      {!canRender && steps.length > 0 && (
        <span className="render-note">
          {toFilm.length === 1 ? '1 Step' : `${toFilm.length} Steps`} still to film before Render.
        </span>
      )}
      <button
        type="button"
        className="btn"
        disabled={locked || unsaved || steps.length === 0}
        title={toFilm.length ? 'Films every Step without a current Take; the others are replayed unfilmed' : 'Films every Step again'}
        onClick={() => void run(() => api.record(demo.id, toFilm.length ? undefined : steps.map((_, i) => i)))}
      >
        <Clapperboard size={16} strokeWidth={1.75} aria-hidden="true" />
        {toFilm.length === 0
          ? 'Film every Step again'
          : toFilm.length === steps.length
            ? 'Film every Step'
            : `Film ${toFilm.length} ${toFilm.length === 1 ? 'Step' : 'Steps'}`}
      </button>
      <button
        type="button"
        className="btn primary"
        disabled={!canRender || locked || unsaved}
        onClick={() => void run(() => api.render(demo.id))}
      >
        <Film size={16} strokeWidth={1.75} aria-hidden="true" /> {demo.state === 'rendered' ? 'Render again' : 'Render'}
      </button>
    </>
  );

  const profileOptions = profiles ?? [];
  const profileKnown = profileValue === '' || profileOptions.some((p) => p.name === profileValue);

  return (
    <div className="screen">
      <TopBar active="demo" demoId={demo.id} crumb={crumb} actions={actions} />
      <main className="demo-plan">
        <div className="demo-main" ref={mainRef}>
          <header className="demo-head">
            <div className="demo-heading">
              <h1>
                {demo.title}{' '}
                <span className={`badge ${stateTone(demo.state) ?? ''}`}>{DEMO_STATE_LABEL[demo.state]}</span>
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
          </header>

          {failedStep !== undefined && (
            <div className="banner failure" role="alert">
              <strong>{failureWhere} could not be filmed.</strong>
              {failureNow ? <code className="failure-error">{failureNow.error}</code> : <span />}
              <button type="button" className="btn" onClick={reviewRepair}>
                {demo.run?.proposal ? 'Review Repair' : `Show ${failureWhere}`}
              </button>
            </div>
          )}

          {demo.state === 'error' && demo.error && (
            <div className="banner" role="alert">
              <div>
                <strong>The last job failed.</strong>
                <p>{demo.error}</p>
              </div>
            </div>
          )}

          {failure && (
            <div className="banner" role="alert">
              <div>
                <strong>The Plan was not saved.</strong>
                <p>{failure.message}</p>
                {failure.details.length > 0 && (
                  <ul>
                    {failure.details.map((d) => (
                      <li key={d}>{d}</li>
                    ))}
                  </ul>
                )}
              </div>
            </div>
          )}

          {error && (
            <div className="banner" role="alert">
              <div>
                <strong>That did not work.</strong>
                <p>{error}</p>
              </div>
              <button type="button" className="icon-btn" aria-label="Dismiss" onClick={() => setError(null)}>
                <X size={16} strokeWidth={1.75} aria-hidden="true" />
              </button>
            </div>
          )}

          <FrameGrid demo={viewDemo} selected={current} recording={recording} onSelect={selectStep} />
        </div>

        <aside className="demo-side" aria-label="Demo details">
          <div className="side-head">
            <nav className="tabs" role="tablist" aria-label="Demo sections">
              <button
                type="button"
                role="tab"
                aria-selected={tab === 'plan'}
                className={tab === 'plan' ? 'tab current' : 'tab'}
                onClick={() => setTab('plan')}
              >
                Plan
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={tab === 'outputs'}
                className={tab === 'outputs' ? 'tab current' : 'tab'}
                onClick={() => setTab('outputs')}
              >
                Outputs
              </button>
            </nav>
            {tab === 'plan' && steps.length > 0 && (
              <div className="pager" role="group" aria-label="Step">
                <button
                  type="button"
                  className="icon-btn"
                  aria-label="Previous Step"
                  disabled={current <= firstIndex}
                  onClick={() => selectStep(current - 1)}
                >
                  <ChevronLeft size={16} strokeWidth={1.75} aria-hidden="true" />
                </button>
                <span className="pager-label" aria-live="polite">
                  {current < 0 ? 'Setup' : `Step ${current + 1} of ${steps.length}`}
                </span>
                <button
                  type="button"
                  className="icon-btn"
                  aria-label="Next Step"
                  disabled={current >= steps.length - 1}
                  onClick={() => selectStep(current + 1)}
                >
                  <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />
                </button>
              </div>
            )}
            <details className="demo-menu">
              <summary className="btn small" aria-label="More Demo actions">
                <MoreHorizontal size={16} strokeWidth={1.75} aria-hidden="true" />
              </summary>
              <div className="demo-menu-pop">
                <label className="field menu-field">
                  <span>Auth Profile</span>
                  <select
                    className="select"
                    value={profileValue}
                    disabled={busy || unsaved || profileBusy || profiles === null}
                    title={unsaved ? 'Save the Plan first.' : busy ? 'A job is running on this Demo.' : undefined}
                    onChange={(e) => void chooseProfile(e.target.value)}
                  >
                    <option value="">{`Project default (${projectProfile ?? 'none'})`}</option>
                    {profileOptions.map((p) => (
                      <option key={p.name} value={p.name}>
                        {p.name}
                      </option>
                    ))}
                    {!profileKnown && <option value={profileValue}>{`${profileValue} (not saved)`}</option>}
                  </select>
                </label>
                <button
                  type="button"
                  className="menu-item"
                  disabled={busy}
                  onClick={(e) => {
                    e.currentTarget.closest('details')?.removeAttribute('open');
                    void remove();
                  }}
                >
                  <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" /> Delete Demo
                </button>
              </div>
            </details>
          </div>

          {tab === 'plan' ? (
            <div className="side-body">
              {demo.state === 'needs-repair-decision' && demo.run?.proposal && (
                <RepairCard demo={demo} busy={deciding} onDecide={(accept) => void decide(accept)} />
              )}
              <Inspector
                demo={viewDemo}
                plan={plan}
                step={current}
                action={action}
                failedAction={failureNow?.step === current ? failureNow.action : undefined}
                locked={locked}
                unsaved={unsaved}
                recording={recording}
                pickBlocked={pickBlocked}
                edit={edit}
                onSelectAction={setAction}
                onPick={(a, field) => setPick({ step: current, action: a, field })}
                onStepsChanged={selectStep}
              />
            </div>
          ) : (
            <div className="side-body">
              <OutputsTab demo={viewDemo} locked={locked || unsaved} onError={setError} />
            </div>
          )}
        </aside>

        {pick && (
          <Picker
            demoId={demo.id}
            step={pick.step}
            action={pick.action}
            field={pick.field}
            onClose={() => setPick(null)}
          />
        )}
      </main>
    </div>
  );
}
