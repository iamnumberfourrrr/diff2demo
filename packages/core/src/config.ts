// The committed per-repo config (ADR 0006). Secrets and Auth Profile contents never live here.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import type { BrowserConfig, Viewport } from './engine/browser.ts';
import type { VoiceConfig } from './voice/types.ts';
import type { PlannerConfig } from './planner/types.ts';
import { asObject } from './plan/validate.ts';

export const CONFIG_FILE = 'diff2demo.config.json';

export interface ProjectConfig {
  /** Base URL of the running Target App. */
  url: string;
  /** Command that starts the Target App from the repo root; skipped when `url` already responds. */
  start?: string;
  /** Globs (git pathspec glob syntax) whose changes count as UI. Empty: the whole Change. */
  uiPaths?: string[];
  /** Named Stages: pages the Target App serves to host surfaces that can't be visited directly. Name → path. */
  stages?: Record<string, string>;
  viewport?: Viewport;
  browser?: BrowserConfig;
  /** Auth Profile name (contents live in the user directory). */
  authProfile?: string;
  voice?: VoiceConfig;
  planner?: PlannerConfig;
  /** Most Repairs per recording run. */
  repairAttempts?: number;
  /** Width of the output video, px. */
  outWidth?: number;
}

export const DEFAULTS = {
  viewport: { width: 1920, height: 1080 },
  browser: { source: 'launch' } satisfies BrowserConfig,
  repairAttempts: 2,
  outWidth: 1920,
};

export function configPath(repo: string): string {
  return path.join(repo, CONFIG_FILE);
}

export function loadConfig(repo: string): ProjectConfig | undefined {
  const file = configPath(repo);
  if (!existsSync(file)) return undefined;
  let raw: unknown;
  try {
    raw = JSON.parse(readFileSync(file, 'utf8'));
  } catch (e) {
    throw new Error(`${file}: ${(e as Error).message}`);
  }
  const c = asObject(raw);
  if (!c || typeof c.url !== 'string') throw new Error(`${file}: "url" (base URL of the Target App) is required`);
  if (c.uiPaths !== undefined && !(Array.isArray(c.uiPaths) && c.uiPaths.every((p) => typeof p === 'string'))) {
    throw new Error(`${file}: "uiPaths" must be an array of globs`);
  }
  const forbidden = Object.keys(c).find((k) => /key|token|secret|password/i.test(k));
  if (forbidden) throw new Error(`${file}: "${forbidden}" looks like a secret; keep provider keys in the environment or the user directory, never in the repo`);
  return c as unknown as ProjectConfig; // required fields checked above; the rest are optional
}

export function writeConfig(repo: string, cfg: ProjectConfig): string {
  const file = configPath(repo);
  writeFileSync(file, JSON.stringify(cfg, null, 2) + '\n');
  return file;
}
