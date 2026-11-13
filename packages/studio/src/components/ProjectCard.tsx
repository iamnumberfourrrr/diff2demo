import { useState } from 'react';
import { Check, ChevronRight, Plus, Trash2, X } from 'lucide-react';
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
  const [anchor, setAnchor] = useState<number | null>(null);
  const [hint, setHint] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);
  const canPlan = project.config !== null;
  const bodyId = `project-body-${project.id}`;
  const count = picked.length;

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
    setAnchor(index);
  }

  async function plan() {
    setBusy(true);
    setFailure(null);
    try {
      const demo = await api.planDemo(project.id, picked, hint.trim() === '' ? undefined : hint.trim());
      setPicked([]);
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
      <header className="project-head">
        <button
          type="button"
          className="project-toggle"
          aria-expanded={open}
          aria-controls={bodyId}
          onClick={() => setOpen(!open)}
        >
          <ChevronRight className={open ? 'chev open' : 'chev'} size={16} strokeWidth={1.75} aria-hidden="true" />
          <span className="sr-only">{open ? 'Collapse' : 'Expand'} {project.name}</span>
        </button>
        <div>
          <h2 id={`project-${project.id}`}>{project.name}</h2>
          <p className="mono path">{project.path}</p>
        </div>
        {detail?.git && <GitControls pid={project.id} git={detail.git} />}
        <RemoveProject project={project} />
      </header>

      <div id={bodyId} hidden={!open}>
        {project.configError && (
          <div className="banner" role="alert">
            <div>
              <strong>This project's config cannot be read.</strong>
              <span>{project.configError}</span>
            </div>
          </div>
        )}

        <details className="section" open={needsConfig}>
          <summary>
            <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />
            Configuration
            <span className="muted">{project.config ? 'Saved' : 'Not set up yet'}</span>
          </summary>
          <ConfigEditor pid={project.id} config={project.config} profiles={profiles} />
        </details>

        <section className="section" aria-labelledby={`changes-${project.id}`}>
          <h3 id={`changes-${project.id}`}>Changes</h3>
          {detailError && <div className="empty error" role="alert">{detailError}</div>}
          {!detail && !detailError && <div className="skeleton" aria-label="Loading changes" />}
          {detail && !detail.isGit && (
            <p className="muted">Not a git repository, so there are no changes to plan Demos from.</p>
          )}
          {detail && detail.isGit && detail.changes.length === 0 && <p className="muted">No recent commits.</p>}
          {detail && detail.isGit && detail.changes.length > 0 && (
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
                <button type="button" className="btn" onClick={plan} disabled={busy || !canPlan || count === 0}>
                  <Plus size={16} strokeWidth={1.75} aria-hidden="true" />
                  {busy ? 'Planning…' : count === 0 ? 'Plan Demo' : `Plan Demo from ${count} ${count === 1 ? 'commit' : 'commits'}`}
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
      </div>
    </article>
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
  const added = change.files.reduce((n, f) => n + f.added, 0);
  const removed = change.files.reduce((n, f) => n + f.removed, 0);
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
        {change.author} · {ago(change.when)} ·{' '}
        <details className="diffstat">
          <summary>
            <ChevronRight className="chev" size={14} strokeWidth={1.75} aria-hidden="true" />
            {change.files.length} {change.files.length === 1 ? 'file' : 'files'} · <span className="add">+{added}</span>{' '}
            <span className="del">−{removed}</span>
          </summary>
          <ul>
            {change.files.map((f) => (
              <li key={f.path}>
                <span className="mono">{f.path}</span> <span className="add">+{f.added}</span>{' '}
                <span className="del">−{f.removed}</span>
              </li>
            ))}
          </ul>
        </details>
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
