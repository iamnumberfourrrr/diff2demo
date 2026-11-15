import { useState } from 'react';
import { Check, ChevronRight, Plus, Trash2, X } from 'lucide-react';
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from '@ui-sdk/react/collapsible';
import type {
  AuthProfileInfo,
  ChangeInfo,
  DemoId,
  DemoSummary,
  ProjectId,
  ProjectSummary,
} from '../../shared/api.ts';
import { api, errorText, failureOf, type Failure } from '../api/client.ts';
import { dropProject, useDemo, useProject } from '../api/store.ts';
import { ago, DEMO_STATE_LABEL, seconds, stateTone } from '../lib/format.ts';
import { demoHref } from '../router.ts';
import { ConfigEditor } from './ConfigEditor.tsx';
import { GitControls } from './GitControls.tsx';
import { useStoredFlag } from '../lib/stored.ts';

export function ProjectCard({ project, profiles }: { project: ProjectSummary; profiles: AuthProfileInfo[] }) {
  const { project: detail, error: detailError } = useProject(project.id);
  const needsConfig = project.config === null || project.configError !== undefined;
  const [open, setOpen] = useStoredFlag(`diff2demo.project.${project.id}.expanded`, () => true);
  const [picked, setPicked] = useState<string[]>([]);
  /** The uncommitted work is picked instead of commits: the two never mix in one Change. */
  const [uncommittedPicked, setUncommittedPicked] = useState(false);
  const [anchor, setAnchor] = useState<number | null>(null);
  const [hint, setHint] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);
  const canPlan = project.config !== null;
  const count = picked.length;
  const uncommitted = detail?.uncommitted ?? [];

  function pick(index: number, shift: boolean) {
    const changes = detail?.changes ?? [];
    const sha = changes[index]?.sha;
    if (sha === undefined) return;
    if (shift && anchor !== null) {
      const range = changes.slice(Math.min(anchor, index), Math.max(anchor, index) + 1).map((c) => c.sha);
      setPicked((p) => [...new Set([...p, ...range])]);
      return;
    }
    setPicked((p) => (p.includes(sha) ? p.filter((s) => s !== sha) : [...p, sha]));
    setUncommittedPicked(false);
    setAnchor(index);
  }

  async function plan() {
    setBusy(true);
    setFailure(null);
    const h = hint.trim() === '' ? undefined : hint.trim();
    try {
      const demo = uncommittedPicked ? await api.planUncommitted(project.id, h) : await api.planDemo(project.id, picked, h);
      setPicked([]);
      setUncommittedPicked(false);
      setAnchor(null);
      location.hash = demoHref(demo.id);
    } catch (e) {
      setFailure(failureOf(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <article className="project" aria-labelledby={`project-${project.id}`}>
      <Collapsible open={open} onOpenChange={(next) => setOpen(next)}>
      <header className="project-head">
        <CollapsibleTrigger className="project-toggle">
          <ChevronRight className={open ? 'chev open' : 'chev'} size={16} strokeWidth={1.75} aria-hidden="true" />
          <span className="sr-only">{open ? 'Collapse' : 'Expand'} {project.name}</span>
        </CollapsibleTrigger>
        <div>
          <h2 id={`project-${project.id}`}>{project.name}</h2>
          <p className="mono path">{project.path}</p>
        </div>
        {detail?.git && <GitControls pid={project.id} git={detail.git} />}
        <RemoveProject project={project} />
      </header>

      <CollapsiblePanel className="project-body">
        {project.configError && (
          <div className="banner" role="alert">
            <div>
              <strong>This project's config cannot be read.</strong>
              <span>{project.configError}</span>
            </div>
          </div>
        )}

        <Collapsible className="section disclosure" defaultOpen={needsConfig}>
          <CollapsibleTrigger className="disclosure-trigger">
            <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />
            Configuration
            <span className="muted">{project.config ? 'Saved' : 'Not set up yet'}</span>
          </CollapsibleTrigger>
          <CollapsiblePanel className="disclosure-body">
            <ConfigEditor pid={project.id} config={project.config} profiles={profiles} />
          </CollapsiblePanel>
        </Collapsible>

        <BriefDemo pid={project.id} disabled={!canPlan} />
        <BlankDemo pid={project.id} disabled={!canPlan} />

        <section className="section" aria-labelledby={`changes-${project.id}`}>
          <h3 id={`changes-${project.id}`}>Changes</h3>
          {detailError && <div className="empty error" role="alert">{detailError}</div>}
          {!detail && !detailError && <div className="skeleton" aria-label="Loading changes" />}
          {detail && !detail.isGit && (
            <p className="muted">Not a git repository, so there are no changes to plan Demos from. Plan from a Brief instead.</p>
          )}
          {detail && detail.isGit && detail.changes.length === 0 && uncommitted.length === 0 && (
            <p className="muted">No commits or uncommitted changes in this folder yet.</p>
          )}
          {detail && detail.isGit && (detail.changes.length > 0 || uncommitted.length > 0) && (
            <>
              <div className="change-plan">
                <label className="field grow">
                  <span className="sr-only">Hint for the planner</span>
                  <input
                    className="input"
                    value={hint}
                    placeholder="Hint for the planner (optional)"
                    onChange={(e) => setHint(e.target.value)}
                  />
                </label>
                <button type="button" className="btn" onClick={plan} disabled={busy || !canPlan || (count === 0 && !uncommittedPicked)}>
                  <Plus size={16} strokeWidth={1.75} aria-hidden="true" />
                  {busy
                    ? 'Planning…'
                    : uncommittedPicked
                      ? 'Plan Demo from uncommitted changes'
                      : count === 0 ? 'Plan Demo' : `Plan Demo from ${count} ${count === 1 ? 'commit' : 'commits'}`}
                </button>
              </div>
              {!canPlan && <p className="muted meta">Save the config to plan Demos.</p>}
              {failure && (
                <div className="empty error" role="alert">
                  {failure.message}
                  {failure.details.map((d) => (
                    <div key={d}>{d}</div>
                  ))}
                </div>
              )}
              <ul className="changes">
                {uncommitted.length > 0 && (
                  <UncommittedRow
                    files={uncommitted}
                    selected={uncommittedPicked}
                    onPick={() => {
                      setUncommittedPicked(!uncommittedPicked);
                      setPicked([]);
                      setAnchor(null);
                    }}
                  />
                )}
                {detail.changes.map((c, i) => (
                  <ChangeRow
                    key={c.sha}
                    change={c}
                    selected={picked.includes(c.sha)}
                    onPick={(shift) => pick(i, shift)}
                    demos={project.demos.filter((d) => d.change !== undefined && d.change.shas.some((s) => c.sha.startsWith(s)))}
                  />
                ))}
              </ul>
            </>
          )}
        </section>

        <section className="section" aria-labelledby={`demos-${project.id}`}>
          <h3 id={`demos-${project.id}`}>Demos</h3>
          {project.demos.length === 0 && <p className="muted">No Demos for this project yet.</p>}
          {project.demos.length > 0 && (
            <ul className="demo-list">
              {project.demos.map((d) => (
                <DemoRow key={d.id} demo={d} />
              ))}
            </ul>
          )}
        </section>
      </CollapsiblePanel>
      </Collapsible>
    </article>
  );
}

/** A Demo written by hand on the Live Page: a title, no Change, no planner. */
function BlankDemo({ pid, disabled }: { pid: ProjectId; disabled: boolean }) {
  const [title, setTitle] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function create() {
    setBusy(true);
    setError(null);
    try {
      const demo = await api.createBlankDemo(pid, title.trim());
      setTitle('');
      location.hash = demoHref(demo.id);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className="section blank-demo" onSubmit={(e) => { e.preventDefault(); void create(); }}>
      <h3>Blank Demo</h3>
      <p className="muted">Show it once on the Live Page and the Studio writes the Steps. No commits or planner needed.</p>
      <div className="change-plan">
        <label className="field grow">
          <span className="sr-only">Title of the Blank Demo</span>
          <input className="input" value={title} placeholder="Title, e.g. Exporting a report" onChange={(e) => setTitle(e.target.value)} />
        </label>
        <button type="submit" className="btn" disabled={busy || disabled || title.trim() === ''}>
          <Plus size={16} strokeWidth={1.75} aria-hidden="true" /> {busy ? 'Creating…' : 'Create Blank Demo'}
        </button>
      </div>
      {disabled && <p className="muted meta">Save the config to create Demos.</p>}
      {error && <div className="empty error" role="alert">{error}</div>}
    </form>
  );
}

/** A Demo planned from a Brief: what to show, in the author's words, and the Target App as it is now. No git needed. */
function BriefDemo({ pid, disabled }: { pid: ProjectId; disabled: boolean }) {
  const [brief, setBrief] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function plan() {
    setBusy(true);
    setError(null);
    try {
      const demo = await api.planBrief(pid, brief.trim());
      setBrief('');
      location.hash = demoHref(demo.id);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className="section blank-demo" onSubmit={(e) => { e.preventDefault(); void plan(); }}>
      <h3>Plan from a Brief</h3>
      <p className="muted">Say what the Demo should show. The planner opens the Target App as it is now and writes the Steps. No commits needed.</p>
      <label className="field">
        <span className="sr-only">Brief: what the Demo should show</span>
        <textarea
          className="input"
          rows={3}
          value={brief}
          placeholder="e.g. Sign in, add a task called “Ship the launch post”, then mark it done"
          onChange={(e) => setBrief(e.target.value)}
        />
      </label>
      <div className="change-plan">
        <button type="submit" className="btn" disabled={busy || disabled || brief.trim() === ''}>
          <Plus size={16} strokeWidth={1.75} aria-hidden="true" /> {busy ? 'Planning…' : 'Plan Demo from the Brief'}
        </button>
      </div>
      {disabled && <p className="muted meta">Save the config to plan Demos.</p>}
      {error && <div className="empty error" role="alert">{error}</div>}
    </form>
  );
}

/** Files of a Change with lines added and removed, folded. */
function Diffstat({ files }: { files: ChangeInfo['files'] }) {
  const added = files.reduce((n, f) => n + f.added, 0);
  const removed = files.reduce((n, f) => n + f.removed, 0);
  return (
    <details className="diffstat">
      <summary>
        <ChevronRight className="chev" size={14} strokeWidth={1.75} aria-hidden="true" />
        {files.length} {files.length === 1 ? 'file' : 'files'} · <span className="add">+{added}</span>{' '}
        <span className="del">−{removed}</span>
      </summary>
      <ul>
        {files.map((f) => (
          <li key={f.path}>
            <span className="mono">{f.path}</span> <span className="add">+{f.added}</span>{' '}
            <span className="del">−{f.removed}</span>
          </li>
        ))}
      </ul>
    </details>
  );
}

/** The work not yet committed under the project folder, as one pickable Change. */
function UncommittedRow({ files, selected, onPick }: { files: ChangeInfo['files']; selected: boolean; onPick: () => void }) {
  return (
    <li className={selected ? 'change selected' : 'change'}>
      <div className="change-head">
        <button type="button" className="change-pick" aria-pressed={selected} aria-label="Select the uncommitted changes" onClick={onPick}>
          {selected ? <Check size={14} strokeWidth={2.25} aria-hidden="true" /> : null}
        </button>
        <code className="sha-chip">uncommitted</code>
        <span className="subject">Uncommitted changes</span>
      </div>
      <div className="muted meta">
        Not committed yet · <Diffstat files={files} />
      </div>
    </li>
  );
}

/** One commit of the Changes list. Shift-click on the pick control selects a range from the last pick. */
function ChangeRow({
  change,
  selected,
  onPick,
  demos,
}: {
  change: ChangeInfo;
  selected: boolean;
  onPick: (shift: boolean) => void;
  demos: DemoSummary[];
}) {
  const latest = [...demos].sort((a, b) => (a.updatedAt < b.updatedAt ? 1 : -1))[0];
  const tone = latest ? stateTone(latest.state) : undefined;

  return (
    <li className={selected ? 'change selected' : 'change'}>
      <div className="change-head">
        <button
          type="button"
          className="change-pick"
          aria-pressed={selected}
          aria-label={`Select commit ${change.subject}`}
          onMouseDown={(e) => {
            if (e.shiftKey) e.preventDefault();
          }}
          onClick={(e) => onPick(e.shiftKey)}
        >
          {selected ? <Check size={14} strokeWidth={2.25} aria-hidden="true" /> : null}
        </button>
        <code className="sha-chip">{change.sha.slice(0, 7)}</code>
        <span className="subject">{change.subject}</span>
        {latest && <span className={`badge ${tone ?? ''}`}>{DEMO_STATE_LABEL[latest.state]}</span>}
      </div>
      <div className="muted meta">
        {change.author} · {ago(change.when)} · <Diffstat files={change.files} />
      </div>
      {latest && (
        <div className="change-demo">
          <div className="change-demo-head">
            <span className="demo-title">{latest.title}</span>
            <span className="muted meta">
              {latest.steps} Steps · updated {ago(latest.updatedAt)}
            </span>
            <a className="btn primary small" href={demoHref(latest.id)}>
              Open Demo
            </a>
          </div>
          <DemoFilmstrip demoId={latest.id} />
        </div>
      )}
    </li>
  );
}

/** The Demo's shots in Step order, with each Step's duration once it is known. */
function DemoFilmstrip({ demoId }: { demoId: DemoId }) {
  const { demo, error } = useDemo(demoId);
  if (error) return null;
  if (!demo) return <div className="skeleton filmstrip-skeleton" aria-label="Loading frames" />;
  const frames = demo.plan.steps.map((_, i) => ({
    shot: demo.media.shots[i] ?? null,
    duration: demo.timeline?.[i]?.duration ?? demo.media.clips[i]?.duration,
    failed: demo.run?.steps[i] === 'failed',
  }));
  if (!frames.some((f) => f.shot)) return null;
  return (
    <ol className="filmstrip" aria-label="Frames">
      {frames.map((f, i) => (
        <li key={i} className={f.failed ? 'failed' : undefined}>
          {f.shot ? <img src={f.shot} alt="" /> : <span className="filmstrip-empty" />}
          <span className="filmstrip-cap">
            <span className="filmstrip-num">{String(i + 1).padStart(2, '0')}</span>
            {f.failed && <X size={12} strokeWidth={2.25} role="img" aria-label="Failed" />}
            {f.duration !== undefined && <span className="filmstrip-dur">{seconds(f.duration)}</span>}
          </span>
        </li>
      ))}
    </ol>
  );
}

function DemoRow({ demo }: { demo: DemoSummary }) {
  const tone = stateTone(demo.state);
  return (
    <li className="demo-row">
      <a href={demoHref(demo.id)} className="demo-link">
        <span className="demo-title">{demo.title}</span>
        <span className="muted meta">
          {demo.steps} Steps · updated {ago(demo.updatedAt)}
        </span>
      </a>
      <span className={`badge ${tone ?? ''}`}>
        {DEMO_STATE_LABEL[demo.state]}
      </span>
    </li>
  );
}

function RemoveProject({ project }: { project: ProjectSummary }) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function remove() {
    setBusy(true);
    setError(null);
    try {
      await api.removeProject(project.id);
      dropProject(project.id);
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  }

  if (!confirming) {
    return (
      <button type="button" className="btn small" onClick={() => setConfirming(true)}>
        <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" />
        Remove
      </button>
    );
  }
  return (
    <div className="confirm">
      <span>Remove {project.name} from the Studio. Nothing in the repository is changed.</span>
      <button type="button" className="btn danger small" onClick={remove} disabled={busy}>
        Remove project
      </button>
      <button type="button" className="btn small" onClick={() => setConfirming(false)} disabled={busy}>
        Keep
      </button>
      {error && <span className="error-text">{error}</span>}
    </div>
  );
}
