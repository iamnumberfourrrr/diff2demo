// Every route of shared/api.ts.
import { randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs';
import path from 'node:path';
import {
  applyPick, authProfilePath, detectProject, loginProfile, openPicker, userDir, validatePlan, writeConfig,
  type PickCandidate, type Plan, type PickerSession, type ProjectConfig,
} from '@diff2demo/core';
import type { AuthProfileInfo, DemoId, PickerFrame, ProjectDetail, ProjectId } from '../shared/api.ts';
import { HttpError, STREAMED, asBody, bool, int, optStr, readJson, route, str, type Route } from './http.ts';
import type { Bus, Queue } from './jobs.ts';
import type { ConfigWatcher } from './config-watch.ts';
import {
  announce, configChanged, effective, ensureApp, planJob, recordJob, renderJob, voiceClip,
  type Env,
} from './pipelines.ts';
import {
  asProjectConfig, demoDetail, demoDir, demoState, findDemo, mediaUrl, now, projectDetail, projectSummary, readMeta, takesOf,
  readPlan, readRegistry, repoOf, requireConfig, resolveChange, savePlan, studioDir, writeMeta, writeRegistry,
} from './store.ts';
import { fetchRemotes, pullFastForward, switchBranch } from './git.ts';

interface Picker {
  sid: string;
  session: PickerSession;
  pid: ProjectId;
  did: DemoId;
  step: number;
  action: number;
  field: 'selector' | 'to';
  image: string;
  shots: number;
  candidate?: PickCandidate;
}

interface Login { name: string; finish: () => void; saved: Promise<string> }

export interface Server {
  bus: Bus;
  queue: Queue;
  env: Env;
  watcher: ConfigWatcher;
  pickers: Map<string, Picker>;
  logins: Map<string, Login>;
}

function demoOf(did: string): { pid: ProjectId; dir: string; repo: string } {
  const { pid, dir } = findDemo(did);
  return { pid, dir, repo: repoOf(pid) };
}

function index(v: string, what: string): number {
  if (!/^\d+$/.test(v)) throw new HttpError(400, `${what} must be a number`);
  return Number(v);
}

function plannedDemo(dir: string): Plan {
  const plan = readPlan(dir);
  if (!plan?.steps.length) throw new HttpError(409, 'This Demo has no Plan yet');
  return plan;
}

async function pickerFrame(p: Picker): Promise<PickerFrame> {
  await p.session.screenshot(p.image);
  p.shots += 1;
  return {
    sessionId: p.sid,
    imageUrl: `${mediaUrl(p.image)}?v=${p.shots}`,
    viewport: p.session.viewport,
    step: p.step,
    action: p.action,
    field: p.field,
    candidate: p.candidate,
  };
}

function authProfiles(): AuthProfileInfo[] {
  const dir = path.join(userDir(), 'auth');
  if (!existsSync(dir)) return [];
  return readdirSync(dir).filter((f) => f.endsWith('.json')).map((f) => {
    const file = path.join(dir, f);
    const origins = new Set<string>();
    try {
      const state = JSON.parse(readFileSync(file, 'utf8')) as { cookies?: { domain?: string }[]; origins?: { origin?: string }[] };
      for (const c of state.cookies ?? []) if (c.domain) origins.add(c.domain.replace(/^\./, ''));
      for (const o of state.origins ?? []) if (o.origin) origins.add(o.origin);
    } catch {
      // an unreadable profile still lists, with no origins
    }
    return { name: f.slice(0, -5), savedAt: statSync(file).mtime.toISOString(), origins: [...origins] };
  }).sort((a, b) => a.name.localeCompare(b.name));
}

/** The `?limit=` of a project detail: how many commits it lists (default 30, at most 500). */
function limitOf(url: URL): number {
  const raw = url.searchParams.get('limit');
  if (raw === null) return 30;
  const n = Number(raw);
  if (!Number.isInteger(n) || n < 1 || n > 500) throw new HttpError(400, '"limit" must be a whole number from 1 to 500');
  return n;
}

/** A non-empty list of strings: the `shas` of a Change. */
const isShaList = (x: unknown): x is string[] => Array.isArray(x) && x.length > 0 && x.every((s) => typeof s === 'string');

export function routes(s: Server): Route[] {
  const { env, queue, bus } = s;
  const closePicker = async (sid: string) => {
    const p = s.pickers.get(sid);
    if (!p) return;
    s.pickers.delete(sid);
    await p.session.close().catch(() => {});
    rmSync(p.image, { force: true });
  };

  /** The project's repository, for git actions: 400 when the folder is not a git repository. */
  const gitRepo = (pid: ProjectId): string => {
    const repo = repoOf(pid);
    if (!existsSync(path.join(repo, '.git'))) throw new HttpError(400, `${repo} is not a git repository`);
    return repo;
  };
  /** Git actions move the working tree, so they wait for the project's jobs (which read it) to finish. */
  const assertIdle = (pid: ProjectId): void => {
    const busy = queue.list().some((j) => j.projectId === pid && (j.state === 'queued' || j.state === 'running' || j.state === 'waiting'));
    if (busy) throw new HttpError(409, 'A job is running in this project; git actions wait until it finishes');
  };
  /** A switched or pulled tree may no longer match the Target App's pages: stop Studio's app for it (the next job restarts it). */
  const stopTargetApp = (repo: string): void => {
    env.apps.get(repo)?.app.stop();
    env.apps.delete(repo);
  };
  /** Answers a git action with the project's fresh detail, and tells every open view of it. */
  const answerGit = async (repo: string, url: URL): Promise<ProjectDetail> => {
    const detail = await projectDetail(repo, limitOf(url));
    bus.send({ type: 'project', project: projectSummary(repo) });
    return detail;
  };

  return [
    // ---- projects ----
    route('GET', '/api/projects', async () => readRegistry().filter((r) => existsSync(r)).map(projectSummary)),
    route('POST', '/api/projects', async ({ req }) => {
      const repo = path.resolve(str(asBody(await readJson(req)), 'path'));
      if (!existsSync(repo) || !statSync(repo).isDirectory()) throw new HttpError(400, `${repo} is not a folder`);
      const reg = readRegistry();
      if (!reg.includes(repo)) writeRegistry([...reg, repo]);
      s.watcher.watch(repo);
      const summary = projectSummary(repo);
      bus.send({ type: 'project', project: summary });
      return summary;
    }),
    route('GET', '/api/projects/:pid', async ({ params, url }) => projectDetail(repoOf(params.pid), limitOf(url))),
    route('DELETE', '/api/projects/:pid', async ({ params }) => {
      const repo = repoOf(params.pid);
      writeRegistry(readRegistry().filter((r) => r !== repo));
      s.watcher.unwatch(repo);
      return {};
    }),
    route('POST', '/api/projects/:pid/detect', async ({ params }) => detectProject(repoOf(params.pid)).config),
    route('PUT', '/api/projects/:pid/config', async ({ params, req }) => {
      const repo = repoOf(params.pid);
      const cfg = asProjectConfig(await readJson(req));
      const clean = JSON.parse(JSON.stringify(cfg)) as ProjectConfig; // drops undefined keys; same shape as core's config
      writeConfig(repo, clean);
      configChanged(env, repo); // the watcher would notice too; this answers before its settle delay
      return projectSummary(repo);
    }),
    route('POST', '/api/projects/:pid/git/switch', async ({ params, req, url }) => {
      const repo = gitRepo(params.pid);
      const branch = str(asBody(await readJson(req)), 'branch');
      assertIdle(params.pid);
      await switchBranch(repo, branch);
      stopTargetApp(repo);
      return answerGit(repo, url);
    }),
    route('POST', '/api/projects/:pid/git/fetch', async ({ params, url }) => {
      const repo = gitRepo(params.pid);
      assertIdle(params.pid);
      await fetchRemotes(repo);
      return answerGit(repo, url);
    }),
    route('POST', '/api/projects/:pid/git/pull', async ({ params, url }) => {
      const repo = gitRepo(params.pid);
      assertIdle(params.pid);
      await pullFastForward(repo);
      stopTargetApp(repo);
      return answerGit(repo, url);
    }),
    route('POST', '/api/projects/:pid/demos', async ({ params, req }) => {
      const pid = params.pid;
      const repo = repoOf(pid);
      const body = asBody(await readJson(req));
      requireConfig(repo);
      const shas = body.shas;
      if (!isShaList(shas)) throw new HttpError(400, '"shas" must be a non-empty list of commit ids');
      const change = await resolveChange(repo, shas);
      const did = randomBytes(6).toString('hex');
      const dir = demoDir(pid, did);
      mkdirSync(dir, { recursive: true });
      writeMeta(dir, { id: did, projectId: pid, title: change.subject, change, state: 'planning', updatedAt: now() });
      queue.enqueue('plan', pid, did, `Plan ${change.subject}`, planJob(env, pid, repo, dir, change.shas, optStr(body, 'hint')));
      announce(env, pid, repo, dir);
      return projectSummary(repo).demos.find((d) => d.id === did)!;
    }),

    // ---- demos ----
    route('GET', '/api/demos/:did', async ({ params }) => {
      const { pid, dir } = demoOf(params.did);
      return demoDetail(pid, dir);
    }),
    route('PUT', '/api/demos/:did/plan', async ({ params, req }) => {
      const { pid, dir, repo } = demoOf(params.did);
      if (queue.busy(params.did)) throw new HttpError(409, 'A job is running for this Demo; edit the Plan when it finishes');
      let plan: Plan;
      try {
        plan = validatePlan(await readJson(req));
      } catch (e) {
        if (e instanceof HttpError) throw e;
        const [head = 'Invalid plan', ...details] = (e as Error).message.split('\n').map((l) => l.trim());
        throw new HttpError(400, head.replace(/:$/, ''), details);
      }
      savePlan(dir, plan);
      const meta = readMeta(dir);
      meta.title = plan.title;
      meta.updatedAt = now();
      // An edit settles a failed job: what the Demo is now follows from its Takes.
      if (meta.state === 'error') {
        meta.state = 'draft';
        delete meta.error;
      }
      writeMeta(dir, meta);
      announce(env, pid, repo, dir);
      return demoDetail(pid, dir);
    }),
    route('DELETE', '/api/demos/:did', async ({ params }) => {
      const { pid, dir, repo } = demoOf(params.did);
      if (queue.busy(params.did)) throw new HttpError(409, 'A job is running for this Demo');
      rmSync(dir, { recursive: true, force: true });
      bus.send({ type: 'project', project: projectSummary(repo) });
      return { pid };
    }),
    route('POST', '/api/demos/:did/record', async ({ params, req }) => {
      const { pid, dir, repo } = demoOf(params.did);
      const plan = plannedDemo(dir);
      const raw = asBody(await readJson(req)).steps;
      let steps: number[];
      if (raw === undefined) {
        steps = takesOf(dir, plan).flatMap((s, i) => (s.state === 'fresh' ? [] : [i]));
        if (!steps.length) throw new HttpError(409, 'Every Step already has a fresh Take; pick the Steps to film again');
      } else {
        if (!Array.isArray(raw) || !raw.length || !raw.every((i) => Number.isInteger(i) && i >= 0 && i < plan.steps.length)) {
          throw new HttpError(400, `"steps" must list Step indexes from 0 to ${plan.steps.length - 1}`);
        }
        steps = [...new Set(raw as number[])].sort((a, b) => a - b);
      }
      const what = steps.length === 1 ? `Step ${steps[0]! + 1}` : steps.length === plan.steps.length ? 'every Step' : `${steps.length} Steps`;
      return queue.enqueue('record', pid, params.did, `Record ${what} of ${readMeta(dir).title}`, recordJob(env, pid, repo, dir, params.did, steps));
    }),
    route('POST', '/api/demos/:did/repair', async ({ params, req }) => {
      const { pid, dir } = demoOf(params.did);
      const accept = bool(asBody(await readJson(req)), 'accept');
      const resolve = env.decisions.get(params.did);
      if (!resolve || readMeta(dir).state !== 'needs-repair-decision') throw new HttpError(409, 'No Repair is waiting for a decision');
      const meta = readMeta(dir);
      meta.state = 'recording';
      if (meta.run) delete meta.run.proposal;
      writeMeta(dir, meta);
      resolve(accept);
      return demoDetail(pid, dir);
    }),
    route('POST', '/api/demos/:did/voice/:step', async ({ params }) => {
      const { dir, repo } = demoOf(params.did);
      try {
        return await voiceClip(repo, dir, index(params.step, 'Step'));
      } catch (e) {
        if (e instanceof HttpError) throw e;
        throw new HttpError(400, (e as Error).message);
      }
    }),
    route('PUT', '/api/demos/:did/auth-profile', async ({ params, req }) => {
      const { pid, dir, repo } = demoOf(params.did);
      if (queue.busy(params.did)) throw new HttpError(409, 'A job is running for this Demo');
      const raw = asBody(await readJson(req)).name;
      if (raw !== null && typeof raw !== 'string') throw new HttpError(400, '"name" must be an Auth Profile name or null');
      if (raw !== null && !authProfiles().some((a) => a.name === raw)) throw new HttpError(400, `No Auth Profile "${raw}"`);
      const meta = readMeta(dir);
      const before = meta.authProfile;
      if (raw === null) delete meta.authProfile;
      else meta.authProfile = raw;
      // Takes keep showing who was signed in when they were filmed; film them again to change it.
      meta.updatedAt = now();
      writeMeta(dir, meta);
      announce(env, pid, repo, dir);
      return demoDetail(pid, dir);
    }),
    route('POST', '/api/demos/:did/render', async ({ params }) => {
      const { pid, dir, repo } = demoOf(params.did);
      const state = demoState(readMeta(dir), takesOf(dir, plannedDemo(dir)));
      if (state !== 'recorded' && state !== 'rendered') throw new HttpError(409, 'Render needs a fresh Take of every Step; record the missing ones first');
      return queue.enqueue('render', pid, params.did, `Render ${readMeta(dir).title}`, renderJob(env, pid, repo, dir));
    }),

    // ---- picker ----
    route('POST', '/api/demos/:did/picker', async ({ params, req }) => {
      const { pid, dir, repo } = demoOf(params.did);
      const body = asBody(await readJson(req));
      const step = int(body, 'step');
      const action = int(body, 'action');
      const field = optStr(body, 'field') === 'to' ? 'to' : 'selector';
      const c = requireConfig(repo);
      const plan = plannedDemo(dir);
      await ensureApp(env, repo, c, () => {});
      const e = effective(c, dir);
      let session: PickerSession;
      try {
        session = await openPicker(plan, step, action, { browser: e.browser, session: e.session, baseUrl: c.url });
      } catch (err) {
        throw new HttpError(409, (err as Error).message);
      }
      const sid = randomBytes(6).toString('hex');
      const imgDir = path.join(studioDir(), 'picker');
      mkdirSync(imgDir, { recursive: true });
      const p: Picker = { sid, session, pid, did: params.did, step, action, field, image: path.join(imgDir, `picker-${sid}.png`), shots: 0 };
      s.pickers.set(sid, p);
      return pickerFrame(p);
    }),
    route('POST', '/api/picker/:sid/pick', async ({ params, req }) => {
      const p = s.pickers.get(params.sid);
      if (!p) throw new HttpError(404, 'That picker has closed; open it again');
      const body = asBody(await readJson(req));
      try {
        p.candidate = await p.session.pick(int(body, 'x'), int(body, 'y'));
      } catch (e) {
        throw new HttpError(422, (e as Error).message);
      }
      return pickerFrame(p);
    }),
    route('POST', '/api/picker/:sid/apply', async ({ params, req }) => {
      const p = s.pickers.get(params.sid);
      if (!p) throw new HttpError(404, 'That picker has closed; open it again');
      if (!p.candidate) throw new HttpError(409, 'Pick an element first');
      const selector = optStr(asBody(await readJson(req)), 'selector') ?? p.candidate.selector;
      const { dir, repo } = demoOf(p.did);
      if (queue.busy(p.did)) throw new HttpError(409, 'A job is running for this Demo; apply when it finishes');
      const plan = plannedDemo(dir);
      try {
        applyPick(plan, p.step, p.action, p.field, selector, p.candidate.fingerprint);
      } catch (e) {
        throw new HttpError(409, (e as Error).message);
      }
      savePlan(dir, plan);
      const meta = readMeta(dir);
      meta.state = 'draft';
      meta.updatedAt = now();
      writeMeta(dir, meta);
      await closePicker(params.sid);
      announce(env, p.pid, repo, dir);
      return demoDetail(p.pid, dir);
    }),
    route('DELETE', '/api/picker/:sid', async ({ params }) => {
      await closePicker(params.sid);
      return {};
    }),

    // ---- jobs and events ----
    route('GET', '/api/jobs', async () => queue.list()),
    route('POST', '/api/jobs/:id/cancel', async ({ params }) => queue.cancel(params.id)),
    route('GET', '/api/events', async ({ res }) => {
      bus.attach(res);
      return STREAMED;
    }),

    // ---- Auth Profiles ----
    route('GET', '/api/auth-profiles', async () => authProfiles()),
    route('POST', '/api/auth-profiles', async ({ req }) => {
      const body = asBody(await readJson(req));
      const name = str(body, 'name');
      const url = str(body, 'url');
      try {
        authProfilePath(name);
      } catch (e) {
        throw new HttpError(400, (e as Error).message);
      }
      if (!/^https?:\/\//.test(url)) throw new HttpError(400, '"url" must be an http(s) URL');
      const loginId = randomBytes(6).toString('hex');
      const done = Promise.withResolvers<void>();
      const saved = loginProfile(name, url, done.promise);
      saved.catch(() => {}).finally(() => s.logins.delete(loginId));
      s.logins.set(loginId, { name, finish: () => done.resolve(), saved });
      return { loginId };
    }),
    route('POST', '/api/auth-logins/:loginId/finish', async ({ params }) => {
      const login = s.logins.get(params.loginId);
      if (!login) throw new HttpError(404, 'That sign-in has already ended');
      login.finish();
      try {
        await login.saved;
      } catch (e) {
        throw new HttpError(500, `Saving the Auth Profile failed: ${(e as Error).message}`);
      }
      const info = authProfiles().find((a) => a.name === login.name);
      if (!info) throw new HttpError(500, 'The Auth Profile was not saved');
      return info;
    }),
  ];
}
