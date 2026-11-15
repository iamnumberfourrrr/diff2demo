// A project's git repository: its Changes (commits and uncommitted work) and state for the Project card, and the
// actions that move it (switch, fetch, pull).
import { execFile } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { promisify } from 'node:util';
import { orderedCommits, uncommittedFiles } from '@diff2demo/core';
import type { ChangeInfo, GitBranch, GitState } from '../shared/api.ts';
import { HttpError } from './http.ts';

const run = promisify(execFile);

/**
 * Whether the folder is in a git work tree: its own, or a parent's (a project in a monorepo's subfolder).
 * `.git` may be a file (worktrees, submodules), so existence is the test.
 */
export function insideGit(dir: string): boolean {
  for (let d = path.resolve(dir); ; d = path.dirname(d)) {
    if (existsSync(path.join(d, '.git'))) return true;
    if (path.dirname(d) === d) return false;
  }
}

/** Recent commits touching the project folder, newest first; none in a repository without commits yet. */
export async function listChanges(repo: string, limit: number): Promise<ChangeInfo[]> {
  if (!insideGit(repo) || (await gitOrNull(repo, ['rev-parse', '--verify', '--quiet', 'HEAD'])) === null) return [];
  // Only commits touching the project folder, with paths relative to it: a monorepo's subfolder is its own project.
  const { stdout } = await run(
    'git',
    ['-C', repo, 'log', '-n', String(limit), '--no-merges', '--numstat', '--relative', '--format=%x1e%H%x1f%s%x1f%an%x1f%aI', '--', '.'],
    { maxBuffer: 64 * 1024 * 1024 },
  );
  return stdout
    .split('\x1e')
    .slice(1)
    .map((chunk) => {
      const [head = '', ...rest] = chunk.split('\n');
      const [sha = '', subject = '', author = '', when = ''] = head.split('\x1f');
      const files = rest
        .filter((l) => l.trim())
        .map((l) => {
          const [a = '', r = '', ...p] = l.split('\t');
          return { path: p.join('\t'), added: Number(a) || 0, removed: Number(r) || 0 };
        });
      return { sha, subject, author, when, files };
    });
}

/** Work not yet committed under the project folder; none outside git. */
export function listUncommitted(repo: string): ChangeInfo['files'] {
  return insideGit(repo) ? uncommittedFiles(repo) : [];
}

/** Full shas of a Change's commits (oldest first) and its name: the commit's subject, or "N commits: <newest subject>". 400 when one is not a commit. */
export async function resolveChange(repo: string, revs: string[]): Promise<{ shas: string[]; subject: string }> {
  for (const rev of revs) {
    if (!/^[0-9a-f]{4,40}$/i.test(rev)) throw new HttpError(400, '"shas" must be commit ids (4–40 hex characters)');
  }
  let shas: string[];
  try {
    shas = orderedCommits(repo, revs);
  } catch (e) {
    throw new HttpError(400, e instanceof Error ? e.message : String(e));
  }
  const { stdout } = await run('git', ['-C', repo, 'log', '-1', '--format=%s', shas[shas.length - 1]!]);
  const newest = stdout.trim();
  return { shas, subject: shas.length === 1 ? newest : `${shas.length} commits: ${newest}` };
}

/** Runs git in `repo`. Never prompts for credentials (the Studio has no terminal to answer). */
async function git(repo: string, args: string[]): Promise<string> {
  try {
    const { stdout } = await run('git', ['-C', repo, ...args], { maxBuffer: 16 * 1024 * 1024, env: { ...process.env, GIT_TERMINAL_PROMPT: '0' } });
    return stdout;
  } catch (e) {
    const err = e as { stderr?: string; message: string };
    // Git's own words ("Your local changes would be overwritten…") are the useful error.
    throw new HttpError(409, err.stderr?.trim() || err.message);
  }
}

/** Trimmed stdout, or null when git exits non-zero (no upstream, detached HEAD, no such ref). */
async function gitOrNull(repo: string, args: string[]): Promise<string | null> {
  try {
    const { stdout } = await run('git', ['-C', repo, ...args], { maxBuffer: 16 * 1024 * 1024 });
    return stdout.trim();
  } catch {
    return null;
  }
}

async function refExists(repo: string, ref: string): Promise<boolean> {
  return (await gitOrNull(repo, ['show-ref', '--verify', '--quiet', ref])) !== null;
}

export async function gitState(repo: string): Promise<GitState> {
  const branch = await gitOrNull(repo, ['symbolic-ref', '--short', '-q', 'HEAD']);
  const head = (await gitOrNull(repo, ['rev-parse', '--short', 'HEAD'])) ?? '';
  const dirty = (await git(repo, ['status', '--porcelain'])).split('\n').filter(Boolean).length;

  const upstream = (await gitOrNull(repo, ['rev-parse', '--abbrev-ref', '@{u}'])) ?? undefined;
  let ahead = 0;
  let behind = 0;
  if (upstream) {
    // `@{u}...HEAD` counts the upstream-only commits first, then HEAD-only ones.
    const [b = '0', a = '0'] = ((await gitOrNull(repo, ['rev-list', '--left-right', '--count', '@{u}...HEAD'])) ?? '').split(/\s+/);
    behind = Number(b);
    ahead = Number(a);
  }

  const refs = await git(repo, ['for-each-ref', '--format=%(refname)%09%(symref)%09%(HEAD)', 'refs/heads', 'refs/remotes']);
  const locals: GitBranch[] = [];
  const remotes: GitBranch[] = [];
  for (const line of refs.split('\n')) {
    const [ref = '', symref = '', current = ''] = line.split('\t');
    if (ref.startsWith('refs/heads/')) {
      locals.push({ name: ref.slice('refs/heads/'.length), remote: false, current: current === '*' });
    } else if (ref.startsWith('refs/remotes/') && !symref) { // origin/HEAD is a symbolic ref: not a branch
      remotes.push({ name: ref.slice('refs/remotes/'.length), remote: true, current: false });
    }
  }
  // A remote branch with a local counterpart is already listed as the local one.
  const localNames = new Set(locals.map((b) => b.name));
  const remoteOnly = remotes.filter((b) => !localNames.has(b.name.slice(b.name.indexOf('/') + 1)));

  return { branch, head, dirty, upstream, ahead, behind, branches: [...locals, ...remoteOnly] };
}

/** Switches to a local branch, or to a remote-tracking one ("origin/x") by creating a local branch that tracks it. */
export async function switchBranch(repo: string, name: string): Promise<void> {
  if (await refExists(repo, `refs/heads/${name}`)) {
    await git(repo, ['switch', name]);
    return;
  }
  if (await refExists(repo, `refs/remotes/${name}`)) {
    const local = name.slice(name.indexOf('/') + 1);
    if (await refExists(repo, `refs/heads/${local}`)) await git(repo, ['switch', local]);
    else await git(repo, ['switch', '--track', name]);
    return;
  }
  throw new HttpError(400, `${name} is not a branch of this repository`);
}

export async function fetchRemotes(repo: string): Promise<void> {
  await git(repo, ['fetch', '--prune']);
}

export async function pullFastForward(repo: string): Promise<void> {
  await git(repo, ['pull', '--ff-only']);
}
