import { useState } from 'react';
import { ArrowDown, ArrowUp, Check, ChevronDown, Download, GitBranch, RefreshCw } from 'lucide-react';
import { Menu, MenuContent, MenuGroup, MenuGroupLabel, MenuItem, MenuTrigger } from '@ui-sdk/react/menu';
import type { GitState, ProjectDetail, ProjectId } from '../../shared/api.ts';
import { api, failureOf, type Failure } from '../api/client.ts';
import { putProjectDetail, useJobs } from '../api/store.ts';
import { isActive } from '../lib/format.ts';

// Menu values: the two actions, or a branch name behind a prefix no branch name can start with.
const FETCH = '\u0000fetch';
const PULL = '\u0000pull';
const BRANCH = '\u0000branch:';

/**
 * A project's repository in one button: it shows the branch, uncommitted count and upstream drift, and its menu
 * holds Fetch, Pull and the branch switch, so the project header carries one control instead of five.
 */
export function GitControls({ pid, git }: { pid: ProjectId; git: GitState }) {
  const { jobs } = useJobs();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);
  const locked = busy || (jobs?.some((j) => j.projectId === pid && isActive(j)) ?? false);
  const locals = git.branches.filter((b) => !b.remote);
  const remotes = git.branches.filter((b) => b.remote);
  const canPull = git.upstream !== null && git.behind > 0;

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

  function choose(value: string) {
    if (value === FETCH) void run(() => api.gitFetch(pid));
    else if (value === PULL) void run(() => api.gitPull(pid));
    else if (value.startsWith(BRANCH)) {
      const name = value.slice(BRANCH.length);
      if (name !== git.branch) void run(() => api.gitSwitch(pid, name));
    }
  }

  const branchItem = (name: string) => (
    <MenuItem key={name} value={BRANCH + name} className="menu-item">
      <Check size={14} strokeWidth={2} aria-hidden="true" className={name === git.branch ? 'git-current' : 'git-current off'} />
      <span className="mono">{name}</span>
    </MenuItem>
  );

  return (
    <div className="git">
      <Menu onAction={choose}>
        <MenuTrigger className="btn small git-btn" disabled={locked} aria-label={`Git: ${git.branch ?? `detached at ${git.head}`}`}>
          {busy ? <RefreshCw size={14} strokeWidth={1.75} className="spin" aria-hidden="true" /> : <GitBranch size={14} strokeWidth={1.75} aria-hidden="true" />}
          <span className="mono git-name">{git.branch ?? git.head}</span>
          {git.upstream && (git.ahead > 0 || git.behind > 0) && (
            <span className="git-sync" title={`${git.ahead} ahead, ${git.behind} behind ${git.upstream}`}>
              {git.ahead > 0 && <><ArrowUp size={12} strokeWidth={1.75} aria-hidden="true" />{git.ahead}</>}
              {git.behind > 0 && <><ArrowDown size={12} strokeWidth={1.75} aria-hidden="true" />{git.behind}</>}
            </span>
          )}
          {git.dirty > 0 && <span className="git-dirty" title="Uncommitted changes in the working tree">{git.dirty} changed</span>}
          <ChevronDown size={14} strokeWidth={1.75} aria-hidden="true" />
        </MenuTrigger>
        <MenuContent className="menu git-menu" side="bottom" align="end" sideOffset={4}>
          <MenuItem value={FETCH} className="menu-item">
            <RefreshCw size={14} strokeWidth={1.75} aria-hidden="true" /> Fetch
          </MenuItem>
          <MenuItem value={PULL} className="menu-item" disabled={!canPull}>
            <Download size={14} strokeWidth={1.75} aria-hidden="true" />
            {canPull ? `Pull ${git.behind} from ${git.upstream}` : git.upstream ? 'Pull (up to date)' : 'Pull (no upstream)'}
          </MenuItem>
          <MenuGroup>
            <MenuGroupLabel className="menu-label">Switch branch</MenuGroupLabel>
            {locals.map((b) => branchItem(b.name))}
          </MenuGroup>
          {remotes.length > 0 && (
            <MenuGroup>
              <MenuGroupLabel className="menu-label">Remote</MenuGroupLabel>
              {remotes.map((b) => branchItem(b.name))}
            </MenuGroup>
          )}
        </MenuContent>
      </Menu>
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
