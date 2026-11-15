// What the planner is asked: write a Plan from a Change, or Repair one failing Step.
import type { Action, Plan, Step } from './plan/types.ts';
import { asObject, extractJson, validatePlan } from './plan/validate.ts';
import type { Planner } from './planner/types.ts';
import type { Change } from './change.ts';
import type { Failure, Repairer } from './takes.ts';

const ACTIONS_SPEC = `Actions (each Step's "actions" run in order while its narration plays):
  {"action":"goto","path":"/route"}                         navigate (relative to the base URL)
  {"action":"click","selector":S,"modifiers":["ControlOrMeta"]?,"double":true?}   hold modifiers for Cmd/Ctrl-click, Shift-click ("Alt","Control","ControlOrMeta","Meta","Shift"); double: double-click
  {"action":"fill","selector":S,"value":"text"}             types the value visibly ("" clears)
  {"action":"press","key":"Enter","selector":S?}
  {"action":"hover","selector":S}
  {"action":"select","selector":S,"value":"option value"}   <select> option
  {"action":"scroll","selector":S?,"by":px?}                scroll element into view, or the page down
  {"action":"highlight","selector":S}                       point at an element without changing it
  {"action":"drag","selector":S,"to":S2}                    drag S onto S2
  {"action":"wait","seconds":n} | {"action":"wait","until":"narration"}   pause; "until narration" holds the next action until the narration ends
  {"action":"waitUntil","until":"visible"|"hidden"|"text"|"url"|"network-idle","value":S|"text"|"url part","timeout":s?,"cut":true}
                                                            wait for slow work (search results, a report, an upload); "cut":true leaves the waiting out of the video
  Add "cut":true to a {"action":"wait","seconds":n} the viewer should not sit through.
Optional on element actions: "at":[fx,fy] (point within the element, fractions), "waitFor":S (selector that must appear afterwards).
Selectors S: CSS, text=Visible text, role=button[name="Export"], [data-testid=...]; "iframe-css >>> inner" enters an iframe.
Prefer data-testid, id, role+name, aria-label.`;

const PLAN_SHAPE = `{
  "version": 2,
  "title": "Short feature name",
  "startPath": "/path/where/the/demo/starts",
  "setup": [],
  "steps": [
    { "narration": "One or two spoken sentences.", "actions": [ { "action": "highlight", "selector": "#thing" } ] }
  ]
}`;

const SYSTEM = `You write scripts for short narrated screen-recorded product demos of web apps.
You may read the working directory (list_files, read_file, search) to find routes and exact selectors. Be economical.
Your final answer is ONLY a JSON object, no prose and no code fences.`;

export interface PlanRequest {
  planner: Planner;
  repo: string;
  /** The code difference to demo; without one, `brief` says what to show. */
  change?: Change;
  /** What to show (GLOSSARY: Brief), when there is no Change. */
  brief?: string;
  /** Accessibility snapshot of the start page, so a Brief's selectors and paths come from the app as it is. */
  page?: string;
  baseUrl: string;
  hint?: string;
  stages?: Record<string, string>;
  log: (line: string) => void;
}

const RULES = `Rules:
- 4 to 10 Steps. Narration: friendly, present tense, at most ~25 words, user value not code. The first Step introduces the feature.
- A Step may have several actions, or none (narration only). Use "setup" only for preparation the viewer must not see (e.g. dismissing a cookie banner).`;

export async function planDemo(r: PlanRequest): Promise<Plan> {
  if (!r.change && !r.brief?.trim()) throw new Error('Planning needs a Change or a Brief');
  const stages = r.stages && Object.keys(r.stages).length
    ? `\nStages (pages that host surfaces you cannot visit directly; use them with goto):\n${Object.entries(r.stages).map(([n, p]) => `  ${n}: ${p}`).join('\n')}\n`
    : '';
  const hint = r.hint ? `\nDirection from the author: ${r.hint}\n` : '';
  const page = r.page ? `\nThe start page as it is now (accessibility snapshot; links show their /url):\n<page>\n${r.page}\n</page>\n` : '';
  const prompt = r.change
    ? `Plan a Demo that introduces what this Change adds, as the user would experience it.
The Target App runs at ${r.baseUrl}. The repository is your working directory.
${hint}${stages}
Changed files: ${r.change.files.join(', ')}
<diff range="${r.change.range}">
${r.change.diff}
</diff>

Return JSON shaped like:
${PLAN_SHAPE}
${ACTIONS_SPEC}
Verify every selector against the NEW source code.
${RULES}
- Only demo what the Change adds or changes, in a natural user flow. Undo changes to saved data before the end if the demo makes any.`
    : `Plan a Demo of what the author describes, on the Target App as it is now. There is no code change.
The Target App runs at ${r.baseUrl}. Your working directory is the project folder; it may hold the app's source code, or nothing but its config.

What to show (the author's Brief): ${r.brief!.trim()}
${hint}${stages}${page}
Return JSON shaped like:
${PLAN_SHAPE}
${ACTIONS_SPEC}
Take selectors and goto paths from the page snapshot (role=…[name="…"], text=…, link /url values) or, when the folder holds the source, from the code.
Only use pages you can see linked from the snapshot or find in the source; do not invent routes.
${RULES}
- Follow the Brief in a natural user flow. Undo changes to saved data before the end if the demo makes any.`;
  const text = await r.planner.run({ system: SYSTEM, prompt, cwd: r.repo, log: r.log });
  return validatePlan(extractJson(text));
}

export interface NarrationRequest {
  planner: Planner;
  repo: string;
  plan: Plan;
  /** Steps (0-based) to write a Narration line for. */
  steps: number[];
  /** Accessibility snapshot of the Live Page, when one is open. */
  snapshot?: string;
  log?: (line: string) => void;
}

/** What a Step's Action does, in the words a viewer would use: Fingerprint name/text, never a selector alone. */
function actionWords(a: Action): string {
  const fp = 'fingerprint' in a ? a.fingerprint : undefined;
  const what = fp ? [fp.role, fp.name ?? fp.text].filter(Boolean).join(' ') || fp.tag : 'selector' in a ? a.selector : '';
  switch (a.action) {
    case 'goto': return `go to ${a.path}`;
    case 'fill': return `type "${a.value}" into ${what}`;
    case 'select': return `choose "${a.value}" in ${what}`;
    case 'press': return `press ${a.key}${what ? ` in ${what}` : ''}`;
    case 'drag': return `drag ${what} onto ${a.toFingerprint?.name ?? a.to}`;
    case 'wait': return a.until === 'narration' ? 'pause until the narration ends' : `wait ${a.seconds ?? 0}s`;
    case 'waitUntil': return `wait until ${a.until}${a.value ? ` ${a.value}` : ''}`;
    case 'scroll': return `scroll${what ? ` to ${what}` : ''}`;
    default: return `${a.action} ${what}`;
  }
}

/** One spoken Narration line per requested Step, written from its Actions and, when open, the Live Page. */
export async function draftNarration(r: NarrationRequest): Promise<{ step: number; text: string }[]> {
  const steps = r.plan.steps.map((s, i) => {
    const mark = r.steps.includes(i) ? 'WRITE' : 'keep';
    const actions = s.actions.map(actionWords).join('; ') || '(no actions)';
    return `Step ${i} [${mark}] narration: ${JSON.stringify(s.narration)}\n  actions: ${actions}`;
  }).join('\n');
  const prompt = `Write the spoken Narration for Steps of a short narrated product Demo titled ${JSON.stringify(r.plan.title)}.
It starts at ${r.plan.startPath}. Each Step is one Narration line spoken while its actions are shown.

${steps}
${r.snapshot ? `\nThe page as it looks now (accessibility snapshot):\n${r.snapshot}\n` : ''}
For every Step marked WRITE, write one line: friendly, present tense, at most 2 sentences and ~25 words, about what the
viewer gains, not the clicks; continue naturally from the neighbouring Steps. Do not change Steps marked keep.
Return JSON shaped like: {"narrations":[{"step":0,"text":"..."}]}`;
  const text = await r.planner.run({ system: NARRATION_SYSTEM, prompt, cwd: r.repo, log: r.log });
  const out = asObject(extractJson(text))?.narrations;
  if (!Array.isArray(out)) throw new Error('The planner answered without "narrations"');
  const lines = new Map<number, string>();
  for (const n of out) {
    const o = asObject(n);
    if (typeof o?.step === 'number' && typeof o.text === 'string' && o.text.trim() && r.steps.includes(o.step)) {
      lines.set(o.step, o.text.replace(/\s+/g, ' ').trim());
    }
  }
  const missing = r.steps.filter((s) => !lines.has(s));
  if (missing.length) throw new Error(`The planner wrote no Narration for Step ${missing.map((s) => s + 1).join(', ')}`);
  return r.steps.map((step) => ({ step, text: lines.get(step)! }));
}

const NARRATION_SYSTEM = `You write the spoken lines of short narrated screen-recorded product demos.
You may read the repository to understand the feature. Your final answer is ONLY a JSON object, no prose and no code fences.`;

/** Plan JSON without Fingerprints: they are noise to the planner. */
function forPrompt(plan: Plan): string {
  return JSON.stringify(plan, (k, v) => (k === 'fingerprint' || k === 'toFingerprint' ? undefined : v), 2);
}

export function plannerRepairer(planner: Planner, repo: string, baseUrl: string, log: (l: string) => void): Repairer {
  return {
    async repair(plan: Plan, f: Failure): Promise<Step | Action[]> {
      const what = f.step < 0 ? 'the Setup' : `Step ${f.step + 1} (steps[${f.step}])`;
      const prompt = `Filming this Plan failed in ${what}, action ${f.action + 1}.
Error: ${f.error}
Page URL at the failure: ${f.url}
The Target App runs at ${baseUrl}. The repository is your working directory; read the source if the page alone does not explain it.

Plan:
${forPrompt(plan)}

Accessibility tree of the page${f.observation.startsWith('(') ? '' : ' (or the iframe the selector points into)'} at the failure:
${f.observation}

Fix ${what} so it works on the page as it is. Keep the narration unless it describes something that cannot be shown.
${ACTIONS_SPEC}
Return ONLY JSON: ${f.step < 0 ? '{"setup": [ ...actions ]}' : '{"step": {"narration": "...", "actions": [ ... ]}}'}`;
      const out = asObject(extractJson(await planner.run({ system: SYSTEM, prompt, cwd: repo, log })));
      const candidate = structuredClone(plan);
      if (f.step < 0) {
        if (!Array.isArray(out?.setup)) throw new Error('Repair answer has no "setup" array');
        candidate.setup = out.setup as Action[];
        return validatePlan(candidate).setup!;
      }
      const step = asObject(out?.step);
      if (!step) throw new Error('Repair answer has no "step" object');
      candidate.steps[f.step] = step as unknown as Step; // validated as part of the whole Plan below
      return validatePlan(candidate).steps[f.step];
    },
  };
}
