import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Clapperboard, ListChecks, X } from 'lucide-react';
import type { DemoId, Job } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { putJob, useJobs } from '../api/store.ts';
import { demoHref } from '../router.ts';
import { isActive, JOB_STATE_LABEL } from '../lib/format.ts';

export function TopBar({
  active,
  demoId,
  crumb,
  actions,
}: {
  active: 'projects' | 'demo';
  demoId?: DemoId;
  crumb?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <header className="top">
      <a className="brand" href="#/">
        <Clapperboard size={22} strokeWidth={1.75} aria-hidden="true" />
        diff2demo
      </a>
      <nav className="nav" aria-label="Studio">
        <a href="#/" aria-current={active === 'projects' ? 'page' : undefined}>
          Projects
        </a>
        {demoId && (
          <a href={demoHref(demoId)} aria-current={active === 'demo' ? 'page' : undefined}>
            Demo
          </a>
        )}
      </nav>
      {crumb && <div className="crumb">{crumb}</div>}
      <div className="top-actions">
        {actions}
        <JobsIndicator />
      </div>
    </header>
  );
}

/** Log and progress lines carry a leading bullet from the producer; the UI does not need it. */
function cleanLine(line: string): string {
  return line.replace(/^\s*•\s*/, '');
}

/** One line for the active job: its progress message, or its state when there is no message. */
function liveLine(job: Job): string {
  const message = job.progress?.message;
  return message ? cleanLine(message) : JOB_STATE_LABEL[job.state];
}

function JobsIndicator() {
  const { jobs } = useJobs();
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: PointerEvent) => {
      if (e.target instanceof Node && root.current?.contains(e.target)) return;
      setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    document.addEventListener('pointerdown', onPointerDown);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown);
      document.removeEventListener('keydown', onKey);
    };
  }, [open]);

  const active = jobs?.filter(isActive) ?? [];
  const recent = jobs?.filter((j) => !isActive(j)).slice(0, 20) ?? [];
  const first = active[0];

  return (
    <div className="jobs" ref={root}>
      <button
        type="button"
        className="btn small jobs-btn"
        aria-expanded={open}
        aria-haspopup="dialog"
        onClick={() => setOpen((o) => !o)}
      >
        <ListChecks size={16} strokeWidth={1.75} aria-hidden="true" />
        {first ? (
          <span className="jobs-live" role="status" title={`${first.label} · ${liveLine(first)}`}>
            {JOB_STATE_LABEL[first.state]}
          </span>
        ) : (
          'Jobs'
        )}
        {active.length > 0 && <span className="count" aria-label={`${active.length} active`}>{active.length}</span>}
      </button>
      {open && (
        <div className="jobs-pop" role="dialog" aria-label="Jobs">
          <header>
            <span>Jobs</span>
            <button type="button" className="icon-btn" aria-label="Close jobs" onClick={() => setOpen(false)}>
              <X size={16} strokeWidth={1.75} aria-hidden="true" />
            </button>
          </header>
          {jobs === null && <p className="jobs-empty">Loading jobs…</p>}
          {jobs !== null && jobs.length === 0 && (
            <p className="jobs-empty">No jobs yet. Planning, Rehearsal, Render and voice work shows up here.</p>
          )}
          {[...active, ...recent].map((j) => (
            <JobRow key={j.id} job={j} />
          ))}
        </div>
      )}
    </div>
  );
}

function JobRow({ job }: { job: Job }) {
  const [showLog, setShowLog] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const active = isActive(job);
  const pct = job.progress && job.progress.total > 0 ? Math.min(100, (job.progress.done / job.progress.total) * 100) : 0;

  async function cancel() {
    setBusy(true);
    setError(null);
    try {
      putJob(await api.cancelJob(job.id));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <article className="job" data-state={job.state}>
      <div className="job-head">
        <a className="label" href={demoHref(job.demoId)} title={job.label}>
          {job.label}
        </a>
        <span className="job-state">{JOB_STATE_LABEL[job.state]}</span>
      </div>
      {job.progress && (
        <>
          <div className="progress" role="progressbar" aria-valuemin={0} aria-valuemax={job.progress.total} aria-valuenow={job.progress.done}>
            <i style={{ transform: `scaleX(${pct / 100})` }} />
          </div>
          {job.progress.message && <p className="job-msg">{cleanLine(job.progress.message)}</p>}
        </>
      )}
      {job.error && <p className="job-err">{job.error}</p>}
      {error && <p className="job-err">{error}</p>}
      <div className="job-head">
        {active && (
          <button type="button" className="btn small" onClick={cancel} disabled={busy}>
            Cancel
          </button>
        )}
        {job.log.length > 0 && (
          <button type="button" className="btn small" onClick={() => setShowLog((v) => !v)} aria-expanded={showLog}>
            {showLog ? 'Hide log' : 'Show log'}
          </button>
        )}
      </div>
      {showLog && <pre className="job-log">{job.log.slice(-60).map(cleanLine).join('\n')}</pre>}
    </article>
  );
}
