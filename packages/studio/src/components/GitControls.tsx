import { useState } from 'react';
import { ArrowDown, ArrowUp, Download, GitBranch, RefreshCw } from 'lucide-react';
import type { GitState, ProjectDetail, ProjectId } from '../../shared/api.ts';
import { api, failureOf, type Failure } from '../api/client.ts';
import { putProjectDetail, useJobs } from '../api/store.ts';
import { isActive } from '../lib/format.ts';

/** Branch, working-tree and upstream state of a project's repository, with switch, fetch and pull. */
export function GitControls({ pid, git }: { pid: ProjectId; git: GitState }) {
  const { jobs } = useJobs();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);
  const locked = busy || (jobs?.some((j) => j.projectId === pid && isActive(j)) ?? false);
  const locals = git.branches.filter((b) => !b.remote);
  const remotes = git.branches.filter((b) => b.remote);

  async function run(action: () => Promise<ProjectDetail>) {
    setBusy(true);
    setFailure(null);
    try {
      putProjectDetail(pid, await action());
    } catch (e) {
      setFailure(failureOf(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="git" aria-label="Git">
      <span className="git-branch">
        <GitBranch size={14} strokeWidth={1.75} aria-hidden="true" />
        <select
          className="git-select"
          aria-label="Branch"
          value={git.branch ?? ''}
          disabled={locked}
          onChange={(e) => run(() => api.gitSwitch(pid, e.target.value))}
        >
          {git.branch === null && (
            <option value="" disabled>
              Detached at {git.head}
            </option>
          )}
          <optgroup label="Local">
            {locals.map((b) => (
              <option key={b.name} value={b.name}>
                {b.name}
              </option>
            ))}
          </optgroup>
          {remotes.length > 0 && (
            <optgroup label="Remote">
              {remotes.map((b) => (
                <option key={b.name} value={b.name}>
                  {b.name}
                </option>
              ))}
            </optgroup>
          )}
        </select>
      </span>
      {git.dirty > 0 && (
        <span className="badge" title="Uncommitted changes in the working tree">
          {git.dirty} changed
        </span>
      )}
      {git.upstream && (
        <span className="muted meta git-sync" title={`Tracking ${git.upstream}`}>
          <ArrowUp size={12} strokeWidth={1.75} aria-hidden="true" />
          {git.ahead}
          <ArrowDown size={12} strokeWidth={1.75} aria-hidden="true" />
          {git.behind}
          <span className="sr-only">
            {git.ahead} ahead, {git.behind} behind {git.upstream}
          </span>
        </span>
      )}
      <button type="button" className="btn small" onClick={() => run(() => api.gitFetch(pid))} disabled={locked}>
        <RefreshCw size={14} strokeWidth={1.75} aria-hidden="true" />
        Fetch
      </button>
      <button
        type="button"
        className="btn small"
        onClick={() => run(() => api.gitPull(pid))}
        disabled={locked || !git.upstream || git.behind === 0}
      >
        <Download size={14} strokeWidth={1.75} aria-hidden="true" />
        Pull
      </button>
      {failure && (
        <div className="empty error git-error" role="alert">
          {failure.message}
          {failure.details.map((d) => (
            <div key={d}>{d}</div>
          ))}
        </div>
      )}
    </div>
  );
}
