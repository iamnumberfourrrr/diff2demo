// Per-user state that never goes into a repository: provider keys and Auth Profiles.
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

/** Environment variables win over `<userDir>/keys.json` ({ "anthropic": "...", ... }). */
export function loadKeys(): Keys {
  const file = path.join(userDir(), 'keys.json');
  const saved: Keys = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : {};
  return {
    anthropic: process.env.ANTHROPIC_API_KEY || saved.anthropic,
    openai: process.env.OPENAI_API_KEY || saved.openai,
    openrouter: process.env.OPENROUTER_API_KEY || saved.openrouter,
    elevenlabs: process.env.ELEVENLABS_API_KEY || saved.elevenlabs,
  };
}

export function authProfilePath(name: string): string {
  if (!/^[\w.-]+$/.test(name)) throw new Error(`Invalid Auth Profile name "${name}" (letters, digits, . _ - only)`);
  const dir = path.join(userDir(), 'auth');
  mkdirSync(dir, { recursive: true });
  return path.join(dir, `${name}.json`);
}
