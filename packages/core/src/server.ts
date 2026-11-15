// Starts the Target App with the configured command and waits for its URL.
import { spawn } from 'node:child_process';
import type { ChildProcess } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';

async function responds(url: string): Promise<boolean> {
  try {
    const r = await fetch(url, { signal: AbortSignal.timeout(2000) });
    return r.status < 500;
  } catch {
    return false;
  }
}

export interface TargetApp { started: boolean; stop(): void }

/** A URL served from this machine, which only a start command (or the author) can bring up. */
function isLocal(url: string): boolean {
  const host = URL.canParse(url) ? new URL(url).hostname : '';
  return host === 'localhost' || host.endsWith('.localhost') || host === '[::1]' || /^127\./.test(host) || host === '0.0.0.0';
}

/**
 * Reuses an app already answering at `url`; otherwise runs `start` (in its own process group) and waits up to `timeoutS`.
 * With no `start` there is nothing to wait for: a live website may be slow or answer a bot check with an error status
 * that a real browser passes, so the browser opens it anyway and reports what it actually gets.
 */
export async function startTargetApp(url: string, start: string | undefined, cwd: string, log: (l: string) => void, timeoutS = 90): Promise<TargetApp> {
  if (await responds(url)) {
    log(`• Target App already running at ${url}`);
    return { started: false, stop() {} };
  }
  if (!start) {
    if (isLocal(url)) throw new Error(`Nothing answers at ${url} and no start command is configured ("start" in the config, or --start)`);
    log(`• ${url} did not answer quickly and there is no start command; opening it in the browser anyway`);
    return { started: false, stop() {} };
  }
  log(`• Starting the Target App: ${start}`);
  const child: ChildProcess = spawn(start, { cwd, shell: true, stdio: 'ignore', detached: true });
  const stop = () => {
    // The shell's whole group: dev servers spawn children that outlive a killed shell.
    try { process.kill(-child.pid!, 'SIGTERM'); } catch { child.kill('SIGTERM'); }
  };
  let exited: number | null = null;
  child.on('exit', (code) => { exited = code ?? -1; });
  for (let waited = 0; waited < timeoutS * 1000; waited += 500) {
    if (exited !== null) throw new Error(`"${start}" exited with code ${exited} before ${url} answered`);
    if (await responds(url)) return { started: true, stop };
    await sleep(500);
  }
  stop();
  throw new Error(`The Target App did not answer at ${url} within ${timeoutS}s`);
}
