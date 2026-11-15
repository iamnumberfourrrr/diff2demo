#!/usr/bin/env node
// diff2demo: Change → narrated Demo. See docs/ROADMAP.md and GLOSSARY.md.
import { parseArgs } from 'node:util';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';
import readline from 'node:readline/promises';
import {
  CONFIG_FILE, DEFAULT_VOICE, RecordingFailed, configPath, detectProject, displayPath, loadConfig,
  openLogin, produce, writeConfig,
} from '@diff2demo/core';
import type { BrowserSourceId, PlannerProviderId, ProjectConfig, VoiceProviderId } from '@diff2demo/core';
import { startStudio } from '@diff2demo/studio/server';

const HELP = `diff2demo: turn a Change into a narrated Demo.

Usage
  diff2demo [render] [--range main...HEAD | --uncommitted | --brief TEXT | --plan file.plan.json] [--out demos/feature.mp4] [--retake 2,5] [options]
                                                                         films each Step without a fresh Take (kept in <out>.takes/), then writes the Demo
  diff2demo plan     [--range main...HEAD | --uncommitted | --brief TEXT] [--out demos/feature.mp4]   write <out>.plan.json only
                     --uncommitted: the work not yet committed; --brief: what to show, planned from the app as it is (no git needed)
  diff2demo init     [--yes] [--force]                                   write ${CONFIG_FILE}
  diff2demo auth login <profile> [--url URL]                             save a signed-in Auth Profile
  diff2demo studio   [repo…] [--port 4545] [--no-open]                   open the Studio (registers the repos, or this one)

Options (override ${CONFIG_FILE})
  --repo DIR            repository of the Change (default .)
  --hint TEXT           extra direction for the planner
  --url URL             base URL of the Target App
  --start CMD           command that starts the Target App
  --browser SOURCE      launch | attach | remote
  --endpoint URL        attach: CDP endpoint of your Chrome; remote: browser service endpoint
  --headed              launch: show the browser
  --profile NAME        Auth Profile to record as (launch/remote)
  --voice P[:VOICE]     kokoro | say | openai | elevenlabs, e.g. say:Samantha
  --planner P[:MODEL]   anthropic | openai | openrouter | claude-code, e.g. openrouter:meta/muse-spark-1.3-contributor
  --planner-url URL     OpenAI-compatible endpoint (e.g. http://localhost:11434/v1 for Ollama)
`;

const { values: o, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    repo: { type: 'string', default: '.' },
    range: { type: 'string' },
    uncommitted: { type: 'boolean', default: false },
    brief: { type: 'string' },
    plan: { type: 'string' },
    out: { type: 'string', default: 'demo.mp4' },
    retake: { type: 'string' },
    hint: { type: 'string' },
    url: { type: 'string' },
    start: { type: 'string' },
    browser: { type: 'string' },
    endpoint: { type: 'string' },
    headed: { type: 'boolean' },
    profile: { type: 'string' },
    voice: { type: 'string' },
    planner: { type: 'string' },
    'planner-url': { type: 'string' },
    yes: { type: 'boolean', short: 'y', default: false },
    force: { type: 'boolean', default: false },
    port: { type: 'string', default: '4545' },
    'no-open': { type: 'boolean', default: false },
    help: { type: 'boolean', short: 'h', default: false },
  },
});

const log = (line: string) => console.log(line);
const repo = path.resolve(o.repo);
const [command = 'render', ...args] = positionals;

try {
  if (o.help) console.log(HELP);
  else if (command === 'render' || command === 'plan') await render(command);
  else if (command === 'init') await init();
  else if (command === 'auth' && args[0] === 'login' && args[1]) await authLogin(args[1]);
  else if (command === 'studio') await studio(args);
  else { console.error(HELP); process.exitCode = 2; }
} catch (e) {
  console.error(`✗ ${(e as Error).message}`);
  process.exitCode = e instanceof RecordingFailed ? 3 : 1;
}

function settings(): ProjectConfig {
  const file = loadConfig(repo);
  const url = o.url ?? file?.url;
  if (!url) throw new Error(`No ${CONFIG_FILE} in ${repo} and no --url. Run: diff2demo init`);
  const c: ProjectConfig = { ...file, url };
  if (o.start) c.start = o.start;
  if (o.browser || o.endpoint || o.headed) {
    c.browser = { ...(c.browser ?? { source: 'launch' }) };
    if (o.browser) c.browser.source = o.browser as BrowserSourceId;
    if (o.endpoint) c.browser.endpoint = o.endpoint;
    if (o.headed) c.browser.headed = true;
  }
  if (o.profile) c.authProfile = o.profile;
  if (o.voice) {
    const [provider, voice] = o.voice.split(':');
    c.voice = { ...(c.voice?.provider === provider ? c.voice : {}), provider: provider as VoiceProviderId, ...(voice && { voice }) };
  }
  if (o.planner || o['planner-url']) {
    const [provider, model] = (o.planner ?? (o['planner-url'] ? 'openai' : 'openrouter')).split(/:(.*)/s);
    c.planner = { provider: provider as PlannerProviderId, ...(model && { model }), ...(o['planner-url'] && { baseUrl: o['planner-url'] }) };
  }
  return c;
}

async function render(command: 'render' | 'plan') {
  const retake = o.retake?.split(',').map((s) => {
    const n = Number(s.trim());
    if (!Number.isInteger(n) || n < 1) throw new Error(`--retake takes Step numbers, e.g. 2,5 (not "${s}")`);
    return n - 1;
  });
  const sources = [o.plan && '--plan', o.range && '--range', o.uncommitted && '--uncommitted', o.brief !== undefined && '--brief'].filter(Boolean);
  if (sources.length > 1) throw new Error(`Use one of ${sources.join(', ')}: each says what to plan from`);
  if (o.brief !== undefined && !o.brief.trim()) throw new Error('--brief needs what the Demo should show');
  const r = await produce({
    repo, config: settings(), out: path.resolve(o.out), planFile: o.plan, range: o.range, uncommitted: o.uncommitted,
    brief: o.brief?.trim(), hint: o.hint, log, retake, stopAfter: command === 'plan' ? 'plan' : undefined,
  });
  log(`✓ Plan     ${displayPath(r.planFile)}`);
  if (r.reportFile) log(`✓ Report   ${displayPath(r.reportFile)}`);
  for (const f of r.outputs) log(`✓ ${f.endsWith('.mp4') ? 'Demo    ' : f.endsWith('.srt') ? 'Captions' : f.endsWith('.gif') ? 'Preview ' : 'Guide   '} ${displayPath(f)}`);
}

async function init() {
  if (existsSync(configPath(repo)) && !o.force) throw new Error(`${CONFIG_FILE} already exists (use --force to replace it)`);
  const { config, basis } = detectProject(repo);
  log(`Detected from ${basis}:`);
  const cfg: ProjectConfig = { ...config, voice: DEFAULT_VOICE };
  if (!o.yes) {
    const rl = readline.createInterface({ input: process.stdin, output: process.stdout });
    const ask = async (q: string, def: string) => (await rl.question(`  ${q} [${def}]: `)).trim() || def;
    cfg.url = await ask('Target App URL', cfg.url);
    const start = await ask('Start command (- for none)', cfg.start ?? '-');
    if (start === '-') delete cfg.start; else cfg.start = start;
    cfg.uiPaths = (await ask('UI paths, comma-separated globs (- for the whole Change)', cfg.uiPaths?.join(', ') || '-'))
      .split(',').map((s) => s.trim()).filter((s) => s && s !== '-');
    const voice = await ask('Voice (kokoro, say, openai, elevenlabs)', 'kokoro');
    if (voice !== 'kokoro') cfg.voice = { provider: voice as VoiceProviderId };
    rl.close();
  } else {
    log(`  url ${cfg.url}\n  start ${cfg.start ?? '(none)'}\n  uiPaths ${cfg.uiPaths?.join(', ') || '(whole Change)'}`);
  }
  log(`✓ ${displayPath(writeConfig(repo, cfg))}  (commit it; keys and Auth Profiles stay in your user directory)`);
}

async function authLogin(name: string) {
  const url = o.url ?? loadConfig(repo)?.url;
  if (!url) throw new Error('auth login needs --url (or a config with "url")');
  const win = await openLogin(name, url);
  log(`Sign in to ${url} in the browser window, then press Enter here (or close the window).`);
  const rl = readline.createInterface({ input: process.stdin, output: process.stdout });
  await Promise.race([rl.question(''), win.closed]);
  rl.close();
  const file = await win.save();
  log(`✓ Auth Profile "${name}" saved to ${file}`);
}

async function studio(paths: string[]) {
  const here = existsSync(configPath(repo)) || existsSync(path.join(repo, '.git')) ? [repo] : [];
  const port = Number(o.port);
  if (!Number.isInteger(port) || port <= 0) throw new Error(`--port must be a port number, not "${o.port}"`);
  const s = await startStudio({ port, repos: paths.length ? paths : here, log });
  log(`✓ Studio at ${s.url}  (Ctrl-C to stop)`);
  if (!o['no-open']) {
    const opener = process.platform === 'darwin' ? 'open' : 'xdg-open';
    spawn(opener, [s.url], { stdio: 'ignore', detached: true }).on('error', () => log(`  (could not run ${opener}; open the URL yourself)`)).unref();
  }
  const stop = Promise.withResolvers<void>();
  process.once('SIGINT', () => stop.resolve());
  process.once('SIGTERM', () => stop.resolve());
  await stop.promise;
  log('Stopping the Studio …');
  await s.close();
}
