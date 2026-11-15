// A Change: the code differences that introduced a feature (a local git range, or a group of commits).
import { execFileSync } from 'node:child_process';
import { readFileSync, statSync } from 'node:fs';
import path from 'node:path';

const EXCLUDES = [
  ':(exclude,glob)**/*.test.*', ':(exclude,glob)**/*.spec.*', ':(exclude,glob)**/__tests__/**',
  ':(exclude,glob)**/node_modules/**', ':(exclude,glob)**/*.lock', ':(exclude,glob)**/package-lock.json',
  ':(exclude,glob)**/pnpm-lock.yaml', ':(exclude,glob)**/*.min.*', ':(exclude,glob)**/*.map',
];

/** Prompts stay bounded; the planner can read files for anything cut off. */
const MAX_DIFF = 120_000;

/** The tree every root commit is diffed against. */
const EMPTY_TREE = '4b825dc642cb6eb9a060e54bf8d69288fbee4904';

/** `range` is a readable label: the git range, or the commit list when the commits are not contiguous. */
export interface Change { range: string; diff: string; files: string[] }

/** A git revision range ("a..b", "HEAD~1") or commits (shas, any order) that together make one Change. */
export type ChangeSpec = string | string[];

type Git = (...args: string[]) => string;

const short = (sha: string) => sha.slice(0, 7);

function gitIn(repo: string): Git {
  return (...args) => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'pipe'] });
}

/** Pathspecs of the files a Change covers: `uiPaths`, or everything, minus tests, lockfiles and build output. */
function pathspecs(uiPaths: string[]): string[] {
  return [...(uiPaths.length ? uiPaths.map((p) => `:(glob)${p}`) : ['.']), ...EXCLUDES];
}

function requireGit(git: Git, repo: string): void {
  try {
    git('rev-parse', '--git-dir');
  } catch {
    throw new Error(`${repo} is not a git repository`);
  }
}

/**
 * `git diff` of `args` with its file list. `--relative`: paths relative to the project folder and only files under it,
 * so a project in a subfolder of its repository reads the same paths its planner opens.
 */
function diffOf(git: Git, args: string[], specs: string[]): { diff: string; files: string[] } {
  return {
    diff: git('diff', '--relative', '--no-color', '-U5', ...args, '--', ...specs),
    files: git('diff', '--relative', '--name-only', ...args, '--', ...specs).split('\n').filter(Boolean),
  };
}

export function readChange(repo: string, spec: ChangeSpec, uiPaths: string[] = []): Change {
  const git = gitIn(repo);
  requireGit(git, repo);
  const specs = pathspecs(uiPaths);
  const where = uiPaths.length ? ` under uiPaths (${uiPaths.join(', ')})` : '';

  if (typeof spec === 'string') {
    const { diff, files } = diffOf(git, [spec], specs);
    if (!diff.trim()) throw new Error(`No changes in "git diff ${spec}"${where} for ${repo}`);
    return { range: spec, files, diff: bounded(diff) };
  }

  const commits = orderCommits(git, spec);
  const oldest = commits[0]!;
  const newest = commits[commits.length - 1]!;
  if (commits.length === 1 || contiguous(git, commits)) {
    const label = commits.length === 1 ? short(newest) : `${short(oldest)}..${short(newest)}`;
    const { diff, files } = diffOf(git, [`${baseOf(git, oldest)}..${newest}`], specs);
    if (!diff.trim()) throw new Error(`No changes in ${label}${where} for ${repo}`);
    return { range: label, files, diff: bounded(diff) };
  }

  // Not contiguous: each commit's own diff, oldest first, so the planner reads them in the order they happened.
  const parts: string[] = [];
  const files = new Set<string>();
  for (const sha of commits) {
    const d = diffOf(git, [`${baseOf(git, sha)}..${sha}`], specs);
    if (!d.diff.trim()) continue;
    const subject = git('log', '-1', '--format=%s', sha).trim();
    parts.push(`# Commit ${short(sha)}: ${subject}\n${d.diff}`);
    for (const f of d.files) files.add(f);
  }
  if (!parts.length) throw new Error(`No changes in ${commits.map(short).join(', ')}${where} for ${repo}`);
  return { range: commits.map(short).join(', '), files: [...files], diff: bounded(parts.join('\n')) };
}

/** Label of the Change made of the work not yet committed. */
export const UNCOMMITTED = 'uncommitted changes';

export interface FileChange { path: string; added: number; removed: number }

/** Files not yet committed under the project folder (modified, staged, deleted, new), with lines added and removed. */
export function uncommittedFiles(repo: string): FileChange[] {
  const git = gitIn(repo);
  requireGit(git, repo);
  const specs = pathspecs([]);
  const tracked = git('diff', '--relative', '--numstat', headOrEmpty(git), '--', ...specs).split('\n').filter(Boolean).map((l) => {
    const [a = '', r = '', ...p] = l.split('\t');
    return { path: p.join('\t'), added: Number(a) || 0, removed: Number(r) || 0 };
  });
  const added = untracked(git, specs).map((p) => ({ path: p, added: lineCount(path.join(repo, p)), removed: 0 }));
  return [...tracked, ...added];
}

/** Lines of a new text file; 0 for binary or very large files, which the diff does not show either. */
function lineCount(file: string): number {
  try {
    if (statSync(file).size > 1_000_000) return 0;
    const text = readFileSync(file, 'utf8');
    if (text.includes('\0')) return 0;
    return text.split('\n').length - (text.endsWith('\n') ? 1 : 0);
  } catch {
    return 0;
  }
}

/**
 * The Change made of the work not yet committed: every tracked file against HEAD (staged or not), plus new files in
 * full. A repository with no commits yet diffs against the empty tree, so a brand-new project can be planned.
 */
export function readUncommitted(repo: string, uiPaths: string[] = []): Change {
  const git = gitIn(repo);
  requireGit(git, repo);
  const specs = pathspecs(uiPaths);
  const tracked = diffOf(git, [headOrEmpty(git)], specs);
  const added = untracked(git, specs);
  // A new file's diff against nothing; git exits 1 when the two differ, which is always here.
  const parts = added.map((f) => {
    try {
      return git('diff', '--no-index', '--no-color', '-U5', '--', '/dev/null', f);
    } catch (e) {
      return String((e as { stdout?: string }).stdout ?? '');
    }
  });
  const diff = [tracked.diff, ...parts].filter((d) => d.trim()).join('\n');
  const where = uiPaths.length ? ` under uiPaths (${uiPaths.join(', ')})` : '';
  if (!diff.trim()) throw new Error(`No uncommitted changes${where} in ${repo}`);
  return { range: UNCOMMITTED, files: [...new Set([...tracked.files, ...added])], diff: bounded(diff) };
}

function headOrEmpty(git: Git): string {
  try {
    return git('rev-parse', '--verify', '--quiet', 'HEAD').trim();
  } catch {
    return EMPTY_TREE;
  }
}

/** New files under the project folder that git does not ignore, relative to it. */
function untracked(git: Git, specs: string[]): string[] {
  return git('ls-files', '--others', '--exclude-standard', '--', ...specs).split('\n').filter(Boolean);
}

/** The full shas of a Change's commits, deduplicated and oldest first. */
export function orderedCommits(repo: string, shas: string[]): string[] {
  return orderCommits(gitIn(repo), shas);
}

function bounded(diff: string): string {
  return diff.length > MAX_DIFF ? diff.slice(0, MAX_DIFF) + '\n…[diff truncated]' : diff;
}

/** Full shas, deduplicated, oldest first: ancestors before descendants, commit time for unrelated commits. */
function orderCommits(git: Git, shas: string[]): string[] {
  if (!shas.length) throw new Error('A Change needs at least one commit');
  const full = [...new Set(shas.map((s) => {
    try {
      return git('rev-parse', '--verify', '--quiet', `${s}^{commit}`).trim();
    } catch {
      throw new Error(`${s} is not a commit`);
    }
  }))];
  const when = new Map(full.map((s) => [s, Number(git('log', '-1', '--format=%ct', s).trim())]));
  return full.sort((a, b) => {
    if (isAncestor(git, a, b)) return -1;
    if (isAncestor(git, b, a)) return 1;
    return when.get(a)! - when.get(b)!;
  });
}

function isAncestor(git: Git, ancestor: string, descendant: string): boolean {
  try {
    git('merge-base', '--is-ancestor', ancestor, descendant);
    return true;
  } catch {
    return false;
  }
}

/** What a commit is diffed against: its first parent, or the empty tree for a root commit. */
function baseOf(git: Git, sha: string): string {
  try {
    return git('rev-parse', '--verify', '--quiet', `${sha}~1`).trim();
  } catch {
    return EMPTY_TREE;
  }
}

/** True when the commits (oldest first) are exactly the first-parent history from the oldest's parent to the newest. */
function contiguous(git: Git, commits: string[]): boolean {
  const oldest = commits[0]!;
  const newest = commits[commits.length - 1]!;
  const base = baseOf(git, oldest);
  const chain = git('rev-list', '--first-parent', base === EMPTY_TREE ? newest : `${base}..${newest}`).split('\n').filter(Boolean);
  const have = new Set(chain);
  return chain.length === commits.length && commits.every((c) => have.has(c));
}
