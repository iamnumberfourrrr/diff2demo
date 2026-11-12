// A Change: the code differences that introduced a feature (M1: a local git range).
import { execFileSync } from 'node:child_process';

const EXCLUDES = [
  ':(exclude,glob)**/*.test.*', ':(exclude,glob)**/*.spec.*', ':(exclude,glob)**/__tests__/**',
  ':(exclude,glob)**/node_modules/**', ':(exclude,glob)**/*.lock', ':(exclude,glob)**/package-lock.json',
  ':(exclude,glob)**/pnpm-lock.yaml', ':(exclude,glob)**/*.min.*', ':(exclude,glob)**/*.map',
];

/** Prompts stay bounded; the planner can read files for anything cut off. */
const MAX_DIFF = 120_000;

export interface Change { range: string; diff: string; files: string[] }

export function readChange(repo: string, range: string, uiPaths: string[] = []): Change {
  const git = (...args: string[]) => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  try {
    git('rev-parse', '--git-dir');
  } catch {
    throw new Error(`${repo} is not a git repository`);
  }
  const specs = [...(uiPaths.length ? uiPaths.map((p) => `:(glob)${p}`) : ['.']), ...EXCLUDES];
  const diff = git('diff', '--no-color', '-U5', range, '--', ...specs);
  if (!diff.trim()) {
    throw new Error(`No changes in "git diff ${range}"${uiPaths.length ? ` under uiPaths (${uiPaths.join(', ')})` : ''} for ${repo}`);
  }
  const files = git('diff', '--name-only', range, '--', ...specs).split('\n').filter(Boolean);
  return { range, files, diff: diff.length > MAX_DIFF ? diff.slice(0, MAX_DIFF) + '\n…[diff truncated]' : diff };
}
