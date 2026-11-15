import { useState } from 'react';
import { GitCommitHorizontal, GitPullRequest, NotebookPen, Plus, SquarePen } from 'lucide-react';
import { Tabs, TabsList, TabsPanel, TabsTab } from '@ui-sdk/react/tabs';
import type { ProjectDetail, ProjectId, ProjectSummary } from '../../shared/api.ts';
import { api, errorText } from '../api/client.ts';
import { demoHref } from '../router.ts';
import { ChangesPanel } from './ChangeList.tsx';

/**
 * The one place a Demo starts, with the source as a tab: commits, a Brief, or nothing (Blank). Pull request is
 * shown, off, so M3 has its slot. Commits lead when the project is a git repository with something to plan.
 */
export function NewDemo({ project, detail, detailError, canPlan }: {
  project: ProjectSummary;
  detail: ProjectDetail | undefined;
  detailError: string | null;
  canPlan: boolean;
}) {
  const [tab, setTab] = useState(() => (project.isGit ? 'commits' : 'brief'));

  return (
    <section className="new-demo" aria-labelledby={`new-${project.id}`}>
      <Tabs value={tab} onValueChange={(v) => { if (typeof v === 'string') setTab(v); }}>
        <header className="new-demo-head">
          <h2 id={`new-${project.id}`}>New Demo</h2>
          <TabsList className="tabs" aria-label="Plan the Demo from">
            <TabsTab value="commits" className="tab" disabled={!project.isGit}>
              <GitCommitHorizontal size={16} strokeWidth={1.75} aria-hidden="true" /> From commits
            </TabsTab>
            <TabsTab value="brief" className="tab">
              <NotebookPen size={16} strokeWidth={1.75} aria-hidden="true" /> From a Brief
            </TabsTab>
            <TabsTab value="blank" className="tab">
              <SquarePen size={16} strokeWidth={1.75} aria-hidden="true" /> Blank
            </TabsTab>
            <TabsTab value="pr" className="tab" disabled title="Coming in M3">
              <GitPullRequest size={16} strokeWidth={1.75} aria-hidden="true" /> Pull request
            </TabsTab>
          </TabsList>
        </header>
        <TabsPanel value="commits" className="new-demo-panel">
          {detailError && <div className="empty error" role="alert">{detailError}</div>}
          {!detail && !detailError && <div className="skeleton tall" aria-label="Loading changes" />}
          {detail && <ChangesPanel project={project} detail={detail} canPlan={canPlan} />}
        </TabsPanel>
        <TabsPanel value="brief" className="new-demo-panel">
          <BriefPanel pid={project.id} canPlan={canPlan} />
        </TabsPanel>
        <TabsPanel value="blank" className="new-demo-panel">
          <BlankPanel pid={project.id} canPlan={canPlan} />
        </TabsPanel>
      </Tabs>
    </section>
  );
}

/** A Demo planned from a Brief: what to show, in the author's words, and the Target App as it is now. */
function BriefPanel({ pid, canPlan }: { pid: ProjectId; canPlan: boolean }) {
  const [brief, setBrief] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function plan() {
    setBusy(true);
    setError(null);
    try {
      const demo = await api.planBrief(pid, brief.trim());
      location.hash = demoHref(demo.id);
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  }

  return (
    <form className="compose" onSubmit={(e) => { e.preventDefault(); void plan(); }}>
      <label className="field">
        <span className="field-label">What should the Demo show?</span>
        <textarea
          className="textarea"
          rows={4}
          value={brief}
          placeholder="e.g. Sign in, add a task called “Ship the launch post”, then mark it done"
          onChange={(e) => setBrief(e.target.value)}
        />
      </label>
      <div className="compose-foot">
        <p className="muted meta">The planner opens the Target App as it is now and writes the Steps. No commits needed.</p>
        <button type="submit" className="btn primary" disabled={busy || !canPlan || brief.trim() === ''}>
          <Plus size={16} strokeWidth={1.75} aria-hidden="true" /> {busy ? 'Planning…' : 'Plan Demo'}
        </button>
      </div>
      {error && <div className="empty error" role="alert">{error}</div>}
    </form>
  );
}

/** A Demo written by hand on the Live Page: a title, no Change, no planner. */
function BlankPanel({ pid, canPlan }: { pid: ProjectId; canPlan: boolean }) {
  const [title, setTitle] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function create() {
    setBusy(true);
    setError(null);
    try {
      const demo = await api.createBlankDemo(pid, title.trim());
      location.hash = demoHref(demo.id);
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  }

  return (
    <form className="compose" onSubmit={(e) => { e.preventDefault(); void create(); }}>
      <label className="field">
        <span className="field-label">Title</span>
        <input className="input" value={title} placeholder="e.g. Exporting a report" onChange={(e) => setTitle(e.target.value)} />
      </label>
      <div className="compose-foot">
        <p className="muted meta">Show it once on the Live Page and the Studio writes the Steps. No commits or planner needed.</p>
        <button type="submit" className="btn primary" disabled={busy || !canPlan || title.trim() === ''}>
          <Plus size={16} strokeWidth={1.75} aria-hidden="true" /> {busy ? 'Creating…' : 'Create Demo'}
        </button>
      </div>
      {error && <div className="empty error" role="alert">{error}</div>}
    </form>
  );
}
