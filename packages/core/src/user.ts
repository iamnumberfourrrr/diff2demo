// Per-user state that never goes into a repository: provider keys (from the nearest `.env` upward of the
// working directory, else the environment) and Auth Profiles.
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

/** `$DIFF2DEMO_HOME`, else `$XDG_CONFIG_HOME/diff2demo`, else `~/.config/diff2demo`. */
export function userDir(): string {
  const dir = process.env.DIFF2DEMO_HOME
    ?? path.join(process.env.XDG_CONFIG_HOME || path.join(os.homedir(), '.config'), 'diff2demo');
  mkdirSync(dir, { recursive: true });
  return dir;
}

export interface Keys {
  anthropic?: string;
  openai?: string;
  openrouter?: string;
  elevenlabs?: string;
}

/**
 * Provider keys: real environment first, then the nearest `.env` file found walking up from the working
 * directory (so a repo checkout's own `.env` applies), e.g. `OPENROUTER_API_KEY=sk-or-…` or `OPENAI_API_KEY=…`.
 * `keys.json` is grandfathered: when nothing above it answers, `<userDir>/keys.json` still works.
 */
export function loadKeys(): Keys {
  const env = loadDotEnv();
  const saved = loadLegacyKeys();
  return {
    anthropic: process.env.ANTHROPIC_API_KEY ?? env.ANTHROPIC_API_KEY ?? saved.anthropic,
    openai: process.env.OPENAI_API_KEY ?? env.OPENAI_API_KEY ?? saved.openai,
    openrouter: process.env.OPENROUTER_API_KEY ?? env.OPENROUTER_API_KEY ?? saved.openrouter,
    elevenlabs: process.env.ELEVENLABS_API_KEY ?? env.ELEVENLABS_API_KEY ?? saved.elevenlabs,
  };
}

/** Nearest `.env` from `dir` upward (its own directory first), parsed as `KEY=value`, `#` comments, optional quotes. */
function loadDotEnv(dir: string = process.cwd()): Record<string, string> {
  let at = path.resolve(dir);
  while (true) {
    const file = path.join(at, '.env');
    if (existsSync(file)) return parseDotEnv(readFileSync(file, 'utf8'));
    const up = path.dirname(at);
    if (up === at) return {};
    at = up;
  }
}

function parseDotEnv(text: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of text.split('\n')) {
    const body = line.trim();
    if (!body || body.startsWith('#')) continue;
    const eq = body.indexOf('=');
    if (eq < 0) continue;
    const key = body.slice(0, eq).trim();
    if (!key || !/^[A-Za-z_][A-Za-z0-9_]*$/.test(key)) continue;
    let value = body.slice(eq + 1).trim();
    if (value.length >= 2 && value.startsWith('"') && value.endsWith('"')) value = value.slice(1, -1);
    else if (value.length >= 2 && value.startsWith("'") && value.endsWith("'")) value = value.slice(1, -1);
    const hash = value.indexOf(' #');
    if (hash >= 0) value = value.slice(0, hash).trimEnd();
    out[key] = value;
  }
  return out;
}

function loadLegacyKeys(): Keys {
  const file = path.join(userDir(), 'keys.json');
  if (!existsSync(file)) return {};
  return JSON.parse(readFileSync(file, 'utf8')) as Keys;
}

export function authProfilePath(name: string): string {
  if (!/^[\w.-]+$/.test(name)) throw new Error(`Invalid Auth Profile name "${name}" (letters, digits, . _ - only)`);
  const dir = path.join(userDir(), 'auth');
  mkdirSync(dir, { recursive: true });
  return path.join(dir, `${name}.json`);
}
