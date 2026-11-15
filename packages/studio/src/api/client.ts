import type {
  Action,
  ApiError,
  AuthProfileInfo,
  ClipInfo,
  DemoDetail,
  DemoSummary,
  Job,
  LiveInput,
  LiveInstance,
  LivePageView,
  LiveResult,
  LiveTarget,
  PickVerb,
  Plan,
  ProjectConfigDTO,
  ProjectDetail,
  ProjectSummary,
} from '../../shared/api.ts';

/** The server answered with a non-2xx status. */
export class ApiFailure extends Error {
  readonly status: number;
  readonly details: string[];

  constructor(status: number, message: string, details: string[] = []) {
    super(message);
    this.name = 'ApiFailure';
    this.status = status;
    this.details = details;
  }
}

/** The server did not answer at all. */
export class Unreachable extends Error {
  constructor() {
    super('The Studio server is not reachable.');
    this.name = 'Unreachable';
  }
}

export interface Failure {
  message: string;
  details: string[];
}

export function failureOf(e: unknown): Failure {
  if (e instanceof ApiFailure) return { message: e.message, details: e.details };
  if (e instanceof Error) return { message: e.message, details: [] };
  return { message: 'Something went wrong.', details: [] };
}

function isApiError(v: unknown): v is ApiError {
  return typeof v === 'object' && v !== null && 'error' in v && typeof v.error === 'string';
}

function parseBody(text: string): unknown {
  if (!text) return {};
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

async function request<T>(method: string, url: string, body?: unknown): Promise<T> {
  let res: Response;
  try {
    res = await fetch(url, {
      method,
      headers: body === undefined ? undefined : { 'content-type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new Unreachable();
  }
  const data = parseBody(await res.text());
  if (!res.ok) {
    if (isApiError(data)) {
      const details = Array.isArray(data.details) ? data.details.filter((d) => typeof d === 'string') : [];
      throw new ApiFailure(res.status, data.error, details);
    }
    throw new ApiFailure(res.status, res.statusText || `Request failed (${res.status}).`);
  }
  if (data === undefined) throw new ApiFailure(res.status, 'The Studio server sent an unreadable response.');
  // Trusted: the response shape is the contract in shared/api.ts, checked by the server.
  return data as T;
}

export const api = {
  projects: () => request<ProjectSummary[]>('GET', '/api/projects'),
  addProject: (path: string) => request<ProjectSummary>('POST', '/api/projects', { path }),
  project: (pid: string) => request<ProjectDetail>('GET', `/api/projects/${pid}`),
  removeProject: (pid: string) => request<unknown>('DELETE', `/api/projects/${pid}`),
  detectConfig: (pid: string) => request<ProjectConfigDTO>('POST', `/api/projects/${pid}/detect`),
  saveConfig: (pid: string, config: ProjectConfigDTO) =>
    request<ProjectSummary>('PUT', `/api/projects/${pid}/config`, config),
  planDemo: (pid: string, shas: string[], hint?: string) =>
    request<DemoSummary>('POST', `/api/projects/${pid}/demos`, hint ? { shas, hint } : { shas }),
  planUncommitted: (pid: string, hint?: string) =>
    request<DemoSummary>('POST', `/api/projects/${pid}/demos`, hint ? { uncommitted: true, hint } : { uncommitted: true }),
  planBrief: (pid: string, brief: string) => request<DemoSummary>('POST', `/api/projects/${pid}/demos`, { brief }),
  createBlankDemo: (pid: string, title: string) => request<DemoSummary>('POST', `/api/projects/${pid}/demos`, { title }),
  gitSwitch: (pid: string, branch: string) => request<ProjectDetail>('POST', `/api/projects/${pid}/git/switch`, { branch }),
  gitFetch: (pid: string) => request<ProjectDetail>('POST', `/api/projects/${pid}/git/fetch`),
  gitPull: (pid: string) => request<ProjectDetail>('POST', `/api/projects/${pid}/git/pull`),

  demo: (did: string) => request<DemoDetail>('GET', `/api/demos/${did}`),
  savePlan: (did: string, plan: Plan) => request<DemoDetail>('PUT', `/api/demos/${did}/plan`, plan),
  setAuthProfile: (did: string, name: string | null) =>
    request<DemoDetail>('PUT', `/api/demos/${did}/auth-profile`, { name }),
  setStartPoint: (did: string, authProfile: string | null) =>
    request<DemoDetail>('PUT', `/api/demos/${did}/start-point`, { authProfile }),
  /** One planner-written line per Step (default: every Step with empty Narration); the caller writes them into the Plan. */
  draftNarration: (did: string, plan: Plan, steps?: number[]) =>
    request<{ narrations: { step: number; text: string }[] }>('POST', `/api/demos/${did}/narration`, steps ? { plan, steps } : { plan }),
  removeDemo: (did: string) => request<unknown>('DELETE', `/api/demos/${did}`),
  /** Films these Steps (default: every Step without a fresh Take). */
  record: (did: string, steps?: number[]) => request<Job>('POST', `/api/demos/${did}/record`, steps ? { steps } : {}),
  decideRepair: (did: string, accept: boolean) =>
    request<DemoDetail>('POST', `/api/demos/${did}/repair`, { accept }),
  synthesizeVoice: (did: string, step: number) => request<ClipInfo>('POST', `/api/demos/${did}/voice/${step}`),
  render: (did: string) => request<Job>('POST', `/api/demos/${did}/render`),

  liveList: () => request<LiveInstance[]>('GET', '/api/live'),
  openLive: (did: string) => request<LivePageView>('POST', `/api/live/${did}`),
  closeLive: (did: string) => request<unknown>('DELETE', `/api/live/${did}`),
  liveInput: (did: string, events: LiveInput[]) => request<LiveResult>('POST', `/api/live/${did}/input`, { events }),
  liveChoose: (did: string, value: string) => request<LiveResult>('POST', `/api/live/${did}/choose`, { value }),
  liveNavigate: (did: string, to: string) => request<LiveResult>('POST', `/api/live/${did}/navigate`, { to }),
  liveTeach: (did: string, on: boolean) => request<LiveResult>('POST', `/api/live/${did}/teach`, { on }),
  liveHover: (did: string, x: number, y: number) => request<LiveTarget | null>('POST', `/api/live/${did}/hover`, { x, y }),
  livePick: (did: string, x: number, y: number) => request<LiveTarget>('POST', `/api/live/${did}/pick`, { x, y }),
  liveCopy: (did: string) => request<{ text: string }>('POST', `/api/live/${did}/copy`),
  liveAct: (did: string, verb: PickVerb, o: { value?: string; to?: { x: number; y: number } } = {}) =>
    request<{ action: Action; url: string }>('POST', `/api/live/${did}/act`, { verb, ...o }),
  liveReplay: (did: string, plan: Plan, step: number, action: number) =>
    request<LivePageView>('POST', `/api/live/${did}/replay`, { plan, step, action }),
  saveLiveAuthProfile: (did: string, name: string) => request<DemoDetail>('POST', `/api/live/${did}/auth-profile`, { name }),

  jobs: () => request<Job[]>('GET', '/api/jobs'),
  cancelJob: (id: string) => request<Job>('POST', `/api/jobs/${id}/cancel`),

  authProfiles: () => request<AuthProfileInfo[]>('GET', '/api/auth-profiles'),
  startLogin: (name: string, url: string) => request<{ loginId: string }>('POST', '/api/auth-profiles', { name, url }),
  finishLogin: (loginId: string) => request<AuthProfileInfo>('POST', `/api/auth-logins/${loginId}/finish`),
};

/** Human text for any thrown value; the message the UI shows next to an action. */
export function errorText(e: unknown): string {
  return failureOf(e).message;
}
