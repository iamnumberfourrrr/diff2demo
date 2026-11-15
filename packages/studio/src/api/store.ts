import { closeDemo } from '../lib/openDemos.ts';
import { useEffect, useSyncExternalStore } from 'react';
import type { DemoDetail, DemoSummary, Job, LivePageView, ProjectDetail, ProjectSummary, ServerEvent } from '../../shared/api.ts';
import { api, failureOf, type Failure } from './client.ts';

export type Connection = 'connecting' | 'live' | 'reconnecting';

interface Store {
  projects: ProjectSummary[] | null;
  projectsError: Failure | null;
  projectDetails: ReadonlyMap<string, ProjectDetail>;
  projectErrors: ReadonlyMap<string, Failure>;
  demos: ReadonlyMap<string, DemoDetail>;
  demoErrors: ReadonlyMap<string, Failure>;
  jobs: Job[] | null;
  jobsError: Failure | null;
  connection: Connection;
  /** The Live Page of each Demo that has one, as last reported. */
  lives: ReadonlyMap<string, LivePageView>;
}

const LOG_LIMIT = 200;

let store: Store = {
  projects: null,
  projectsError: null,
  projectDetails: new Map(),
  projectErrors: new Map(),
  demos: new Map(),
  demoErrors: new Map(),
  jobs: null,
  jobsError: null,
  connection: 'connecting',
  lives: new Map(),
};
const listeners = new Set<() => void>();

function commit(next: Partial<Store>): void {
  store = { ...store, ...next };
  for (const listen of listeners) listen();
}

function subscribe(listen: () => void): () => void {
  listeners.add(listen);
  return () => {
    listeners.delete(listen);
  };
}

function without<V>(map: ReadonlyMap<string, V>, key: string): Map<string, V> {
  const next = new Map(map);
  next.delete(key);
  return next;
}

function upsertDemo(summary: DemoSummary): void {
  if (!store.projects) return;
  const projects = store.projects.map((p) => {
    if (p.id !== summary.projectId) return p;
    const known = p.demos.some((d) => d.id === summary.id);
    const demos = known ? p.demos.map((d) => (d.id === summary.id ? summary : d)) : [summary, ...p.demos];
    return { ...p, demos };
  });
  commit({ projects });
}

export function putProject(project: ProjectSummary): void {
  const list = store.projects ?? [];
  const next = list.some((p) => p.id === project.id)
    ? list.map((p) => (p.id === project.id ? project : p))
    : [...list, project];
  commit({ projects: next });
}

export function dropProject(pid: string): void {
  if (!store.projects) return;
  commit({
    projects: store.projects.filter((p) => p.id !== pid),
    projectDetails: without(store.projectDetails, pid),
  });
}

export function putDemo(demo: DemoDetail): void {
  commit({ demos: new Map(store.demos).set(demo.id, demo), demoErrors: without(store.demoErrors, demo.id) });
  upsertDemo({
    id: demo.id,
    projectId: demo.projectId,
    title: demo.title,
    change: demo.change,
    brief: demo.brief,
    state: demo.state,
    updatedAt: demo.updatedAt,
    steps: demo.steps,
    thumbUrl: demo.thumbUrl,
  });
}

export function dropDemo(did: string): void {
  const projects = store.projects?.map((p) => ({ ...p, demos: p.demos.filter((d) => d.id !== did) }));
  commit({ demos: without(store.demos, did), projects: projects ?? store.projects });
  closeDemo(did);
}

export function putLive(live: LivePageView): void {
  commit({ lives: new Map(store.lives).set(live.demoId, live) });
}

export function putJob(job: Job): void {
  const others = (store.jobs ?? []).filter((j) => j.id !== job.id);
  commit({ jobs: [job, ...others].sort((a, b) => b.createdAt.localeCompare(a.createdAt)) });
}

function appendLog(jobId: string, line: string): void {
  if (!store.jobs) return;
  const jobs = store.jobs.map((j) => (j.id === jobId ? { ...j, log: [...j.log, line].slice(-LOG_LIMIT) } : j));
  commit({ jobs });
}

export async function loadProjects(): Promise<void> {
  try {
    commit({ projects: await api.projects(), projectsError: null });
  } catch (e) {
    commit({ projectsError: failureOf(e) });
  }
}

export async function loadProject(pid: string): Promise<void> {
  try {
    const detail = await api.project(pid);
    putProjectDetail(pid, detail);
  } catch (e) {
    commit({ projectErrors: new Map(store.projectErrors).set(pid, failureOf(e)) });
  }
}

/** Store a project's fresh detail, e.g. the answer to a git action. */
export function putProjectDetail(pid: string, detail: ProjectDetail): void {
  commit({ projectDetails: new Map(store.projectDetails).set(pid, detail), projectErrors: without(store.projectErrors, pid) });
}

async function loadJobs(): Promise<void> {
  try {
    commit({ jobs: await api.jobs(), jobsError: null });
  } catch (e) {
    commit({ jobsError: failureOf(e) });
  }
}

export async function loadDemo(did: string): Promise<void> {
  try {
    putDemo(await api.demo(did));
  } catch (e) {
    commit({ demoErrors: new Map(store.demoErrors).set(did, failureOf(e)) });
  }
}

/** Fetch a Demo after a mutation whose response is not the Demo itself. Errors propagate to the caller. */
export async function refreshDemo(did: string): Promise<void> {
  putDemo(await api.demo(did));
}

/** Reload everything the UI shows; used on first connect and after the stream drops. */
async function resync(): Promise<void> {
  await Promise.all([
    loadProjects(),
    loadJobs(),
    ...[...store.projectDetails.keys()].map(loadProject),
    ...[...store.demos.keys()].map(loadDemo),
  ]);
}

function parseEvent(text: string): ServerEvent | undefined {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return undefined;
  }
  if (typeof value === 'object' && value !== null && 'type' in value && typeof value.type === 'string') {
    // Trusted: the event shape is the contract in shared/api.ts.
    return value as ServerEvent;
  }
  return undefined;
}

function apply(event: ServerEvent): void {
  switch (event.type) {
    case 'job':
      putJob(event.job);
      return;
    case 'demo':
      putDemo(event.demo);
      return;
    case 'project':
      putProject(event.project);
      return;
    case 'log':
      appendLog(event.jobId, event.line);
      return;
    case 'live':
      putLive(event.live);
      return;
  }
}

let source: EventSource | undefined;
let users = 0;
let dropped = false;

function connect(): void {
  const es = new EventSource('/api/events');
  source = es;
  void resync();
  es.onopen = () => {
    commit({ connection: 'live' });
    if (dropped) {
      dropped = false;
      void resync();
    }
  };
  es.onerror = () => {
    dropped = true;
    commit({ connection: 'reconnecting' });
  };
  es.onmessage = (msg: MessageEvent<string>) => {
    const event = parseEvent(msg.data);
    if (event) apply(event);
  };
}

/** Open the live event stream while at least one consumer is mounted. Returns the matching stop. */
export function startLive(): () => void {
  users += 1;
  if (!source) connect();
  return () => {
    users -= 1;
    if (users === 0) {
      source?.close();
      source = undefined;
    }
  };
}

export function useConnection(): Connection {
  return useSyncExternalStore(subscribe, () => store.connection);
}

export function useProjects(): { projects: ProjectSummary[] | null; error: Failure | null } {
  const projects = useSyncExternalStore(subscribe, () => store.projects);
  const error = useSyncExternalStore(subscribe, () => store.projectsError);
  return { projects, error };
}

export function useProject(pid: string): { project: ProjectDetail | undefined; error: string | null } {
  const project = useSyncExternalStore(subscribe, () => store.projectDetails.get(pid));
  const failure = useSyncExternalStore(subscribe, () => store.projectErrors.get(pid) ?? null);
  useEffect(() => {
    void loadProject(pid);
  }, [pid]);
  return { project, error: failure?.message ?? null };
}

export function useJobs(): { jobs: Job[] | null; error: Failure | null } {
  const jobs = useSyncExternalStore(subscribe, () => store.jobs);
  const error = useSyncExternalStore(subscribe, () => store.jobsError);
  return { jobs, error };
}

export function useDemo(did: string): { demo: DemoDetail | undefined; error: Failure | null } {
  const demo = useSyncExternalStore(subscribe, () => store.demos.get(did));
  const error = useSyncExternalStore(subscribe, () => store.demoErrors.get(did) ?? null);
  useEffect(() => {
    void loadDemo(did);
  }, [did]);
  return { demo, error };
}

export function useLive(did: string): LivePageView | null {
  return useSyncExternalStore(subscribe, () => store.lives.get(did) ?? null);
}

/** Every Live Page the Studio knows of, as last reported (closed ones included until reopened). */
export function useLives(): ReadonlyMap<string, LivePageView> {
  return useSyncExternalStore(subscribe, () => store.lives);
}