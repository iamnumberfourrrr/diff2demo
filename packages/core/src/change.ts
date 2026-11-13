// A Change: the code differences that introduced a feature (a local git range, or a group of commits).
import { execFileSync } from 'node:child_process';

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

export function readChange(repo: string, spec: ChangeSpec, uiPaths: string[] = []): Change {
  const git = gitIn(repo);
  try {
    git('rev-parse', '--git-dir');
  } catch {
    throw new Error(`${repo} is not a git repository`);
  }
  const specs = [...(uiPaths.length ? uiPaths.map((p) => `:(glob)${p}`) : ['.']), ...EXCLUDES];
  const where = uiPaths.length ? ` under uiPaths (${uiPaths.join(', ')})` : '';

  if (typeof spec === 'string') {
    const diff = git('diff', '--no-color', '-U5', spec, '--', ...specs);
    if (!diff.trim()) throw new Error(`No changes in "git diff ${spec}"${where} for ${repo}`);
    const files = git('diff', '--name-only', spec, '--', ...specs).split('\n').filter(Boolean);
    return { range: spec, files, diff: bounded(diff) };
  }

  const commits = orderCommits(git, spec);
  const oldest = commits[0]!;
  const newest = commits[commits.length - 1]!;
  if (commits.length === 1 || contiguous(git, commits)) {
    const range = `${baseOf(git, oldest)}..${newest}`;
    const label = commits.length === 1 ? short(newest) : `${short(oldest)}..${short(newest)}`;
    const diff = git('diff', '--no-color', '-U5', range, '--', ...specs);
    if (!diff.trim()) throw new Error(`No changes in ${label}${where} for ${repo}`);
    const files = git('diff', '--name-only', range, '--', ...specs).split('\n').filter(Boolean);
    return { range: label, files, diff: bounded(diff) };
  }

  // Not contiguous: each commit's own diff, oldest first, so the planner reads them in the order they happened.
  const parts: string[] = [];
  const files = new Set<string>();
  for (const sha of commits) {
    const range = `${baseOf(git, sha)}..${sha}`;
    const diff = git('diff', '--no-color', '-U5', range, '--', ...specs);
    if (!diff.trim()) continue;
    const subject = git('log', '-1', '--format=%s', sha).trim();
    parts.push(`# Commit ${short(sha)}: ${subject}\n${diff}`);
    for (const f of git('diff', '--name-only', range, '--', ...specs).split('\n').filter(Boolean)) files.add(f);
  }
  if (!parts.length) throw new Error(`No changes in ${commits.map(short).join(', ')}${where} for ${repo}`);
  return { range: commits.map(short).join(', '), files: [...files], diff: bounded(parts.join('\n')) };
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
