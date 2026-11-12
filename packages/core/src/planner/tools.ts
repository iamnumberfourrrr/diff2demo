// Read-only worktree tools shared by every tool-loop provider. Paths are confined to `cwd`;
// failures come back as error results so a bad call never aborts the loop.
import { execFile } from 'node:child_process';
import { lstatSync, readdirSync, readFileSync, realpathSync, statSync } from 'node:fs';
import path from 'node:path';

export interface ToolSpec {
  name: string;
  description: string;
  /** JSON schema for the arguments object. */
  parameters: Record<string, unknown>;
}

export interface ToolOutput {
  content: string;
  isError: boolean;
}

const MAX_LIST = 500;
const MAX_SEARCH = 200;
const DEFAULT_READ_LIMIT = 400;
const MAX_OUTPUT_CHARS = 20_000;
const MAX_LINE_CHARS = 1000;
const MAX_FILE_BYTES = 5_000_000;
const SKIP_DIRS: Record<string, true> = { '.git': true, node_modules: true };

export const TOOL_SPECS: ToolSpec[] = [
  {
    name: 'list_files',
    description: 'List files in the repository (tracked and untracked, ignored files excluded), optionally under a directory and/or matching a glob like "src/**/*.tsx" or "*.css".',
    parameters: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Directory relative to the repo root (default: root).' },
        glob: { type: 'string', description: 'Glob filter. Without "/" it matches the file name only.' },
      },
    },
  },
  {
    name: 'read_file',
    description: 'Read a text file. Output has 1-based line numbers and the total line count.',
    parameters: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'File path relative to the repo root.' },
        offset: { type: 'number', description: '1-based first line to return (default 1).' },
        limit: { type: 'number', description: `Max lines to return (default ${DEFAULT_READ_LIMIT}).` },
      },
      required: ['path'],
    },
  },
  {
    name: 'search',
    description: 'Search file contents with a regular expression. Returns matching lines as "file:line: text".',
    parameters: {
      type: 'object',
      properties: {
        pattern: { type: 'string', description: 'JavaScript regular expression.' },
        path: { type: 'string', description: 'Directory or file relative to the repo root (default: root).' },
        glob: { type: 'string', description: 'Glob filter on files to search.' },
      },
      required: ['pattern'],
    },
  },
];

class ToolError extends Error {}

type Args = Record<string, unknown>;

/** Run one tool. Never throws. */
export async function runTool(cwd: string, name: string, args: Args): Promise<ToolOutput> {
  try {
    const root = realpathSync(cwd);
    let out: string;
    switch (name) {
      case 'list_files': out = await listFiles(root, args); break;
      case 'read_file': out = readFile(root, args); break;
      case 'search': out = await search(root, args); break;
      default: throw new ToolError(`unknown tool "${name}" (available: ${TOOL_SPECS.map((t) => t.name).join(', ')})`);
    }
    const content = out.length <= MAX_OUTPUT_CHARS
      ? out
      : `${out.slice(0, MAX_OUTPUT_CHARS)}\n… [output truncated at ${MAX_OUTPUT_CHARS} chars]`;
    return { content, isError: false };
  } catch (e) {
    return { content: `error: ${e instanceof Error ? e.message : String(e)}`, isError: true };
  }
}

/** One-line description of a call for logs, e.g. `read_file src/App.tsx`. */
export function describeCall(name: string, args: Args): string {
  const target = name === 'search' ? args.pattern : (args.path ?? args.glob);
  const scope = name === 'search' && args.path !== undefined ? ` in ${String(args.path)}` : '';
  return `${name}${target === undefined ? '' : ` ${String(target)}`}${scope}`.slice(0, 120);
}

function optString(v: unknown, field: string): string | undefined {
  if (v === undefined || v === null || v === '') return undefined;
  if (typeof v !== 'string') throw new ToolError(`"${field}" must be a string`);
  return v;
}

function optInt(v: unknown, field: string, min: number): number | undefined {
  if (v === undefined || v === null) return undefined;
  const n = typeof v === 'string' && v.trim() !== '' ? Number(v) : v;
  if (typeof n !== 'number' || !Number.isFinite(n)) throw new ToolError(`"${field}" must be a number`);
  return Math.max(min, Math.floor(n));
}

function isInside(root: string, abs: string): boolean {
  const rel = path.relative(root, abs);
  return rel === '' || (rel !== '..' && !rel.startsWith(`..${path.sep}`) && !path.isAbsolute(rel));
}

/** Resolve a model-supplied path inside `root` (following symlinks); returns the real absolute path. */
function confine(root: string, p: string | undefined): string {
  if (p === undefined || p === '.' || p === './') return root;
  if (path.isAbsolute(p) || /^[a-zA-Z]:[\\/]/.test(p)) throw new ToolError(`absolute paths are not allowed: ${p}`);
  const joined = path.resolve(root, p);
  if (!isInside(root, joined)) throw new ToolError(`path escapes the repository: ${p}`);
  let real: string;
  try {
    real = realpathSync(joined);
  } catch {
    throw new ToolError(`no such file or directory: ${p}`);
  }
  if (!isInside(root, real)) throw new ToolError(`path escapes the repository: ${p}`);
  return real;
}

const toPosix = (p: string) => p.split(path.sep).join('/');

function globToRegExp(glob: string): RegExp {
  let re = '';
  for (let i = 0; i < glob.length; i++) {
    const c = glob[i];
    if (c === '*') {
      if (glob[i + 1] === '*') {
        i++;
        if (glob[i + 1] === '/') { i++; re += '(?:.*/)?'; } else re += '.*';
      } else re += '[^/]*';
    } else if (c === '?') re += '[^/]';
    else if (c === '{') {
      const end = glob.indexOf('}', i);
      if (end < 0) re += '\\{';
      else {
        re += `(?:${glob.slice(i + 1, end).split(',').map((alt) => alt.replace(/[.+^$()|[\]\\]/g, '\\$&').replace(/\*/g, '[^/]*')).join('|')})`;
        i = end;
      }
    } else re += c.replace(/[.+^$()|[\]\\}]/g, '\\$&');
  }
  return new RegExp(`^${re}$`);
}

function makeGlobFilter(glob: string | undefined): (file: string) => boolean {
  if (!glob) return () => true;
  const re = globToRegExp(glob.replace(/^\.\//, ''));
  return glob.includes('/')
    ? (file) => re.test(file)
    : (file) => re.test(file.slice(file.lastIndexOf('/') + 1));
}

interface GitResult {
  code: number;
  stdout: string;
  stderr: string;
}

function git(root: string, args: string[]): Promise<GitResult> {
  const { promise, resolve, reject } = Promise.withResolvers<GitResult>();
  execFile('git', args, { cwd: root, maxBuffer: 64 * 1024 * 1024, encoding: 'utf8' }, (err, stdout, stderr) => {
    if (!err) return resolve({ code: 0, stdout, stderr });
    const code: unknown = err.code;
    if (typeof code === 'number') return resolve({ code, stdout, stderr });
    reject(err); // git not installed, etc.
  });
  return promise;
}

/** True when `root` is the top of a git worktree, so git-relative paths equal root-relative ones. */
async function isGitRoot(root: string): Promise<boolean> {
  try {
    const r = await git(root, ['rev-parse', '--show-toplevel']);
    return r.code === 0 && realpathSync(r.stdout.trim()) === root;
  } catch {
    return false;
  }
}

function isFile(abs: string): boolean {
  try { return lstatSync(abs).isFile(); } catch { return false; }
}

/** Root-relative posix paths of regular files under `dir` (tracked + untracked, minus ignored). */
async function projectFiles(root: string, dir: string): Promise<string[]> {
  const rel = toPosix(path.relative(root, dir)) || '.';
  if (await isGitRoot(root)) {
    const r = await git(root, ['ls-files', '-co', '--exclude-standard', '-z', '--', rel]);
    if (r.code === 0) return r.stdout.split('\0').filter((f) => f && isFile(path.join(root, f)));
  }
  const out: string[] = [];
  const walk = (abs: string) => {
    let entries;
    try { entries = readdirSync(abs, { withFileTypes: true }); } catch { return; }
    entries.sort((a, b) => a.name.localeCompare(b.name));
    for (const e of entries) {
      if (e.isDirectory()) {
        if (!Object.hasOwn(SKIP_DIRS, e.name)) walk(path.join(abs, e.name));
      } else if (e.isFile()) out.push(toPosix(path.relative(root, path.join(abs, e.name))));
    }
  };
  walk(dir);
  return out;
}

async function listFiles(root: string, args: Args): Promise<string> {
  const dir = confine(root, optString(args.path, 'path'));
  if (!statSync(dir).isDirectory()) throw new ToolError(`not a directory: ${String(args.path)}`);
  const match = makeGlobFilter(optString(args.glob, 'glob'));
  const files = (await projectFiles(root, dir)).filter(match);
  if (files.length === 0) return '(no files)';
  const shown = files.slice(0, MAX_LIST).join('\n');
  return files.length > MAX_LIST
    ? `${shown}\n… truncated: showing ${MAX_LIST} of ${files.length} files; narrow with path or glob`
    : shown;
}

function readFile(root: string, args: Args): string {
  const p = optString(args.path, 'path');
  if (!p) throw new ToolError('"path" is required');
  const file = confine(root, p);
  const st = statSync(file);
  if (st.isDirectory()) throw new ToolError(`${p} is a directory; use list_files`);
  if (st.size > MAX_FILE_BYTES) throw new ToolError(`${p} is too large (${st.size} bytes)`);
  const buf = readFileSync(file);
  if (buf.subarray(0, 8000).includes(0)) throw new ToolError(`${p} looks like a binary file`);
  const lines = buf.toString('utf8').split('\n');
  if (lines.at(-1) === '') lines.pop();
  if (lines.length === 0) return `${p}: empty file (0 lines)`;
  const offset = optInt(args.offset, 'offset', 1) ?? 1;
  const limit = optInt(args.limit, 'limit', 1) ?? DEFAULT_READ_LIMIT;
  if (offset > lines.length) throw new ToolError(`offset ${offset} is past the end (${lines.length} lines)`);
  const end = Math.min(lines.length, offset - 1 + limit);
  const body = lines
    .slice(offset - 1, end)
    .map((l, i) => `${offset + i}\t${l.length > MAX_LINE_CHARS ? `${l.slice(0, MAX_LINE_CHARS)}…` : l}`)
    .join('\n');
  const more = end < lines.length ? `; use offset=${end + 1} to continue` : '';
  return `${p} (lines ${offset}-${end} of ${lines.length}${more})\n${body}`;
}

async function search(root: string, args: Args): Promise<string> {
  const pattern = optString(args.pattern, 'pattern');
  if (!pattern) throw new ToolError('"pattern" is required');
  let re: RegExp;
  try {
    re = new RegExp(pattern);
  } catch (e) {
    throw new ToolError(`invalid regex: ${e instanceof Error ? e.message : String(e)}`);
  }
  const target = confine(root, optString(args.path, 'path'));
  const rel = toPosix(path.relative(root, target)) || '.';
  const match = makeGlobFilter(optString(args.glob, 'glob'));

  const hits: string[] = [];
  let truncated = false;
  const add = (file: string, line: number, text: string) => {
    if (hits.length >= MAX_SEARCH) truncated = true;
    else hits.push(`${file}:${line}: ${text.length > MAX_LINE_CHARS ? `${text.slice(0, MAX_LINE_CHARS)}…` : text}`);
  };

  // git grep (ERE) only where ERE and JS regex agree; everything else is scanned in JS.
  const portable = !/\\|\(\?|[*+?}]\?/.test(pattern);
  let viaGit = false;
  if (portable && (await isGitRoot(root))) {
    const r = await git(root, ['grep', '-nE', '-I', '-z', '--untracked', '-e', pattern, '--', rel]);
    if (r.code === 0 || r.code === 1) {
      viaGit = true;
      // -z output per match: "file\0line\0text\n"
      for (const m of r.stdout.matchAll(/([^\0\n]+)\0(\d+)\0([^\n]*)/g)) {
        if (match(m[1])) add(m[1], Number(m[2]), m[3]);
      }
    }
  }

  if (!viaGit) {
    const files = (isFile(target) ? [rel] : await projectFiles(root, target)).filter(match);
    for (const f of files) {
      let buf: Buffer;
      try {
        if (statSync(path.join(root, f)).size > MAX_FILE_BYTES) continue;
        buf = readFileSync(path.join(root, f));
      } catch {
        continue;
      }
      if (buf.subarray(0, 8000).includes(0)) continue;
      buf.toString('utf8').split('\n').forEach((text, i) => { if (re.test(text)) add(f, i + 1, text); });
      if (truncated) break;
    }
  }

  if (hits.length === 0) return '(no matches)';
  return truncated
    ? `${hits.join('\n')}\n… truncated at ${MAX_SEARCH} matches; refine pattern, path or glob`
    : hits.join('\n');
}
