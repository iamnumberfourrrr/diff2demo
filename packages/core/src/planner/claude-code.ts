// Delegates to the local Claude Code CLI (`claude -p`), which runs its own read-only tool loop.
import { spawn } from 'node:child_process';
import { isRecord } from './http.ts';
import type { Planner, PlannerConfig, PlannerRequest } from './types.ts';

const TIMEOUT_MS = 10 * 60_000;
const AUTH_HINT = /authenticat|log ?in|oauth|401|expired|credential|api key/i;

export function createClaudeCodePlanner(cfg: PlannerConfig): Planner {
  return {
    id: 'claude-code',
    run: (req) => runClaude(req, cfg.model),
  };
}

function runClaude(req: PlannerRequest, model: string | undefined): Promise<string> {
  const { promise, resolve, reject } = Promise.withResolvers<string>();
  const args = [
    '-p', '--output-format', 'json',
    '--allowedTools', 'Read,Grep,Glob',
    '--permission-mode', 'default',
  ];
  if (model) args.push('--model', model);
  args.push('--append-system-prompt', req.system);

  const p = spawn('claude', args, { cwd: req.cwd, stdio: ['pipe', 'pipe', 'pipe'] });
  let out = '';
  let err = '';
  p.stdout.on('data', (d: Buffer) => { out += d; });
  p.stderr.on('data', (d: Buffer) => { err += d; });
  p.stdin.on('error', () => {}); // an early-exiting CLI reports through its exit status
  const timer = setTimeout(() => p.kill('SIGTERM'), TIMEOUT_MS);
  p.on('error', (e) => {
    clearTimeout(timer);
    const missing = 'code' in e && e.code === 'ENOENT';
    reject(new Error(missing
      ? '`claude` CLI not found on PATH. Install Claude Code, or choose another planner provider.'
      : `failed to run claude: ${e.message}`));
  });
  p.on('close', (code, signal) => {
    clearTimeout(timer);
    let parsed: unknown;
    try { parsed = JSON.parse(out); } catch { parsed = undefined; }
    const result = isRecord(parsed) && typeof parsed.result === 'string' ? parsed.result : undefined;
    const failed = code !== 0 || (isRecord(parsed) && parsed.is_error === true);
    if (!failed) return resolve((result ?? out).trim());
    let msg = (result ?? (err || out)).trim() || `exit ${code ?? signal}`;
    if (AUTH_HINT.test(msg)) msg += '\n  → run `claude` once and /login, or set ANTHROPIC_API_KEY';
    reject(new Error(`claude exited ${code ?? signal}: ${msg}`));
  });
  p.stdin.end(req.prompt);
  return promise;
}
