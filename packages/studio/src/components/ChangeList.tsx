import { useState } from 'react';
import { Check, ChevronRight, Plus } from 'lucide-react';
import type { ChangeInfo, DemoSummary, ProjectDetail, ProjectSummary } from '../../shared/api.ts';
import { api, failureOf, type Failure } from '../api/client.ts';
import { ago, DEMO_STATE_LABEL, stateTone } from '../lib/format.ts';
import { demoHref } from '../router.ts';

/**
 * New Demo from commits: pick one or more commits (Shift-click for a range) or the uncommitted work, add an
 * optional Hint, and plan. Each commit already planned links to its newest Demo.
 */
export function ChangesPanel({ project, detail, canPlan }: { project: ProjectSummary; detail: ProjectDetail; canPlan: boolean }) {
  const [picked, setPicked] = useState<string[]>([]);
  /** The uncommitted work is picked instead of commits: the two never mix in one Change. */
  const [uncommittedPicked, setUncommittedPicked] = useState(false);
  const [anchor, setAnchor] = useState<number | null>(null);
  const [hint, setHint] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);
  const count = picked.length;
  const uncommitted = detail.uncommitted;

  if (detail.changes.length === 0 && uncommitted.length === 0) {
    return <p className="muted">No commits or uncommitted changes in this folder yet. Plan from a Brief instead.</p>;
  }

  function pick(index: number, shift: boolean) {
    const sha = detail.changes[index]?.sha;
    if (sha === undefined) return;
    if (shift && anchor !== null) {
      const range = detail.changes.slice(Math.min(anchor, index), Math.max(anchor, index) + 1).map((c) => c.sha);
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
      location.hash = demoHref(demo.id);
    } catch (e) {
      setFailure(failureOf(e));
      setBusy(false);
    }
  }

  const label = busy
    ? 'Planning…'
    : uncommittedPicked
      ? 'Plan Demo from uncommitted changes'
      : count === 0 ? 'Pick commits to plan' : `Plan Demo from ${count} ${count === 1 ? 'commit' : 'commits'}`;

  return (
    <div className="compose">
      <ul className="changes" aria-label="Changes">
        {uncommitted.length > 0 && (
          <li className={uncommittedPicked ? 'change selected' : 'change'}>
            <div className="change-head">
              <PickButton
                selected={uncommittedPicked}
                label="Select the uncommitted changes"
                onPick={() => { setUncommittedPicked(!uncommittedPicked); setPicked([]); setAnchor(null); }}
              />
              <code className="sha-chip">uncommitted</code>
              <span className="subject">Uncommitted changes</span>
            </div>
            <div className="muted meta">Not committed yet · <Diffstat files={uncommitted} /></div>
          </li>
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
      <div className="compose-foot">
        <label className="field grow">
          <span className="sr-only">Hint for the planner</span>
          <input className="input" value={hint} placeholder="Hint for the planner (optional)" onChange={(e) => setHint(e.target.value)} />
        </label>
        <button type="button" className="btn primary" onClick={plan} disabled={busy || !canPlan || (count === 0 && !uncommittedPicked)}>
          <Plus size={16} strokeWidth={1.75} aria-hidden="true" />
          {label}
        </button>
      </div>
      {failure && (
        <div className="empty error" role="alert">
          {failure.message}
          {failure.details.map((d) => <div key={d}>{d}</div>)}
        </div>
      )}
    </div>
  );
}

function PickButton({ selected, label, onPick }: { selected: boolean; label: string; onPick: (shift: boolean) => void }) {
  return (
    <button
      type="button"
      className="change-pick"
      aria-pressed={selected}
      aria-label={label}
      // Shift-click picks a range; keep the browser from selecting text on the way.
      onMouseDown={(e) => { if (e.shiftKey) e.preventDefault(); }}
      onClick={(e) => onPick(e.shiftKey)}
    >
      {selected ? <Check size={14} strokeWidth={2.25} aria-hidden="true" /> : null}
    </button>
  );
}

function ChangeRow({ change, selected, onPick, demos }: {
  change: ChangeInfo;
  selected: boolean;
  onPick: (shift: boolean) => void;
  demos: DemoSummary[];
}) {
  const latest = [...demos].sort((a, b) => (a.updatedAt < b.updatedAt ? 1 : -1))[0];
  return (
    <li className={selected ? 'change selected' : 'change'}>
      <div className="change-head">
        <PickButton selected={selected} label={`Select commit ${change.subject}`} onPick={onPick} />
        <code className="sha-chip">{change.sha.slice(0, 7)}</code>
        <span className="subject">{change.subject}</span>
        {latest && (
          <a className={`badge ${stateTone(latest.state) ?? ''}`} href={demoHref(latest.id)} title={`Open “${latest.title}”`}>
            {DEMO_STATE_LABEL[latest.state]}
          </a>
        )}
      </div>
      <div className="muted meta">
        {change.author} · {ago(change.when)} · <Diffstat files={change.files} />
      </div>
    </li>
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
