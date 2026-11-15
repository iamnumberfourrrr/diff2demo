// Every route of shared/api.ts.
import { randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs';
import path from 'node:path';
import {
  authProfilePath, detectProject, draftNarration, openLogin, userDir, validatePlan, writeConfig,
  type LoginWindow, type Plan, type ProjectConfig,
} from '@diff2demo/core';
import type { AuthProfileInfo, ProjectDetail, ProjectId } from '../shared/api.ts';
import { HttpError, STREAMED, asBody, bool, optStr, readJson, route, str, type Route } from './http.ts';
import type { Bus, Queue } from './jobs.ts';
import type { ConfigWatcher } from './config-watch.ts';
import { liveRoutes, type LiveHub } from './live.ts';
import {
  announce, configChanged, effective, ensureApp, planJob, plannerFor, recordJob, renderJob, voiceClip,
  type Env, type PlanSource,
} from './pipelines.ts';
import {
  asProjectConfig, demoDetail, demoDir, demoState, emptyPlan, findDemo, now, projectDetail, projectSummary, readMeta, takesOf,
  readConfig, readPlan, readRegistry, repoOf, requireConfig, savePlan, writeMeta, writeRegistry, type DemoMeta,
} from './store.ts';
import { fetchRemotes, insideGit, listUncommitted, pullFastForward, resolveChange, switchBranch } from './git.ts';

interface Login { name: string; win: LoginWindow }

export interface Server {
  bus: Bus;
  queue: Queue;
  env: Env;
  watcher: ConfigWatcher;
  live: LiveHub;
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

/** The Plan in a request body, validated as a draft. */
function draftPlan(v: unknown): Plan {
  try {
    return validatePlan(v, { draft: true });
  } catch (e) {
    const [head = 'Invalid plan', ...details] = (e as Error).message.split('\n').map((l) => l.trim());
    throw new HttpError(400, head.replace(/:$/, ''), details);
  }
}

/** An Auth Profile name that exists, or null for the Project's own. */
function profileOrNull(raw: unknown): string | null {
  if (raw !== null && typeof raw !== 'string') throw new HttpError(400, 'The Auth Profile must be a saved profile name or null');
  if (raw !== null && !authProfiles().some((a) => a.name === raw)) throw new HttpError(400, `No Auth Profile "${raw}"`);
  return raw;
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
  const { env, queue, bus, live } = s;
  /** A Live Page signed in as another Auth Profile must reopen to show the new identity. */
  const profileChanged = async (did: string, before: string | undefined, after: string | undefined) => {
    if (before !== after) await live.close(did);
  };

  /** The project's repository, for git actions: 400 when the folder is not a git repository. */
  const gitRepo = (pid: ProjectId): string => {
    const repo = repoOf(pid);
    if (!insideGit(repo)) throw new HttpError(400, `${repo} is not a git repository`);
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
      const c = requireConfig(repo);
      const did = randomBytes(6).toString('hex');
      const dir = demoDir(pid, did);
      const hint = optStr(body, 'hint');
      // With a Project Auth Profile, a planned Demo already knows as whom it starts.
      const planned = (meta: Pick<DemoMeta, 'title' | 'change' | 'brief'>, source: PlanSource) => {
        mkdirSync(dir, { recursive: true });
        writeMeta(dir, { id: did, projectId: pid, ...meta, state: 'planning', updatedAt: now(), startPointSet: !!c.authProfile });
        queue.enqueue('plan', pid, did, `Plan ${meta.title}`, planJob(env, pid, repo, dir, source, hint));
        announce(env, pid, repo, dir);
        return projectSummary(repo).demos.find((d) => d.id === did)!;
      };
      if (body.uncommitted === true) {
        if (!insideGit(repo)) throw new HttpError(400, `${repo} is not a git repository`);
        if (!listUncommitted(repo).length) throw new HttpError(400, 'Nothing is uncommitted under this project folder');
        const subject = 'Uncommitted changes';
        return planned({ title: subject, change: { shas: [], subject, uncommitted: true } }, { uncommitted: true });
      }
      if (body.brief !== undefined) {
        const brief = str(body, 'brief').trim();
        if (!brief) throw new HttpError(400, 'Write what the Demo should show');
        // The planner names the Demo; until then its title is the Brief's opening words.
        const title = brief.length > 60 ? `${brief.slice(0, 57).trimEnd()}…` : brief;
        return planned({ title, brief }, { brief });
      }
      if (body.shas !== undefined) {
        const shas = body.shas;
        if (!isShaList(shas)) throw new HttpError(400, '"shas" must be a non-empty list of commit ids');
        const change = await resolveChange(repo, shas);
        return planned({ title: change.subject, change }, { shas: change.shas });
      }
      // A Blank Demo: written by hand on the Live Page, no Change and no planner.
      const title = str(body, 'title').trim();
      mkdirSync(dir, { recursive: true });
      savePlan(dir, emptyPlan(title));
      writeMeta(dir, { id: did, projectId: pid, title, state: 'draft', updatedAt: now(), startPointSet: false });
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
      const plan = draftPlan(await readJson(req));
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
      const silent = steps.filter((i) => !plan.steps[i]?.narration.trim());
      if (silent.length) {
        throw new HttpError(409, `${silent.length === 1 ? 'Step' : 'Steps'} ${silent.map((i) => i + 1).join(', ')} ${silent.length === 1 ? 'has' : 'have'} no Narration yet; write or draft it first`);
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
      const name = profileOrNull(asBody(await readJson(req)).name);
      const c = requireConfig(repo);
      const before = effective(c, dir).session.authProfile;
      const meta = readMeta(dir);
      if (name === null) delete meta.authProfile;
      else meta.authProfile = name;
      // Takes keep showing who was signed in when they were filmed; film them again to change it.
      meta.updatedAt = now();
      writeMeta(dir, meta);
      await profileChanged(params.did, before, effective(c, dir).session.authProfile);
      announce(env, pid, repo, dir);
      return demoDetail(pid, dir);
    }),
    route('PUT', '/api/demos/:did/start-point', async ({ params, req }) => {
      const { pid, dir, repo } = demoOf(params.did);
      if (queue.busy(params.did)) throw new HttpError(409, 'A job is running for this Demo');
      const name = profileOrNull(asBody(await readJson(req)).authProfile);
      const c = requireConfig(repo);
      const before = effective(c, dir).session.authProfile;
      const meta = readMeta(dir);
      if (name === null) delete meta.authProfile;
      else meta.authProfile = name;
      meta.startPointSet = true;
      meta.updatedAt = now();
      writeMeta(dir, meta);
      await profileChanged(params.did, before, effective(c, dir).session.authProfile);
      announce(env, pid, repo, dir);
      return demoDetail(pid, dir);
    }),
    route('POST', '/api/demos/:did/narration', async ({ params, req }) => {
      const { repo } = demoOf(params.did);
      const body = asBody(await readJson(req));
      const plan = draftPlan(body.plan);
      const empty = plan.steps.flatMap((s, i) => (s.narration.trim() ? [] : [i]));
      const raw = body.steps;
      if (raw !== undefined && (!Array.isArray(raw) || !raw.every((i) => Number.isInteger(i) && i >= 0 && i < plan.steps.length))) {
        throw new HttpError(400, `"steps" must list Step indexes from 0 to ${plan.steps.length - 1}`);
      }
      const steps = raw === undefined ? empty : [...new Set(raw as number[])].sort((a, b) => a - b);
      if (!steps.length) throw new HttpError(400, 'Every Step already has Narration');
      const planner = plannerFor(requireConfig(repo));
      try {
        return { narrations: await draftNarration({ planner, repo, plan, steps, snapshot: await live.snapshot(params.did) }) };
      } catch (e) {
        throw new HttpError(502, `The planner could not draft Narration: ${(e as Error).message.split('\n')[0]}`);
      }
    }),
    route('POST', '/api/demos/:did/render', async ({ params }) => {
      const { pid, dir, repo } = demoOf(params.did);
      const state = demoState(readMeta(dir), takesOf(dir, plannedDemo(dir)));
      if (state !== 'recorded' && state !== 'rendered') throw new HttpError(409, 'Render needs a fresh Take of every Step; record the missing ones first');
      return queue.enqueue('render', pid, params.did, `Render ${readMeta(dir).title}`, renderJob(env, pid, repo, dir));
    }),

    ...liveRoutes(live, env),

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
      if (!/^https?:\/\//.test(url) || !URL.canParse(url)) throw new HttpError(400, '"url" must be an http(s) URL');
      // A registered project's Target App may not be running yet: start it, as a Live Page would.
      const origin = new URL(url).origin;
      for (const repo of readRegistry().filter((r) => existsSync(r))) {
        const c = readConfig(repo).config;
        if (c && URL.canParse(c.url) && new URL(c.url).origin === origin) {
          await ensureApp(env, repo, c, () => {}).catch((e: Error) => { throw new HttpError(409, e.message); });
          break;
        }
      }
      let win: LoginWindow;
      try {
        win = await openLogin(name, url);
      } catch (e) {
        throw new HttpError(409, (e as Error).message);
      }
      const loginId = randomBytes(6).toString('hex');
      s.logins.set(loginId, { name, win });
      // Closing the window saves too, so Finish still has a profile to report.
      void win.closed.then(() => win.save()).catch(() => {});
      return { loginId };
    }),
    route('POST', '/api/auth-logins/:loginId/finish', async ({ params }) => {
      const login = s.logins.get(params.loginId);
      if (!login) throw new HttpError(404, 'That sign-in has already ended');
      s.logins.delete(params.loginId);
      try {
        await login.win.save();
      } catch (e) {
        throw new HttpError(500, `Saving the Auth Profile failed: ${(e as Error).message}`);
      }
      const info = authProfiles().find((a) => a.name === login.name);
      if (!info) throw new HttpError(500, 'The Auth Profile was not saved');
      return info;
    }),
  ];
}
