// What the planner is asked: write a Plan from a Change, or Repair one failing Step.
import type { Action, Plan, Step } from './plan/types.ts';
import { asObject, extractJson, validatePlan } from './plan/validate.ts';
import type { Planner } from './planner/types.ts';
import type { Change } from './change.ts';
import type { Failure, Repairer } from './takes.ts';

const ACTIONS_SPEC = `Actions (each Step's "actions" run in order while its narration plays):
  {"action":"goto","path":"/route"}                         navigate (relative to the base URL)
  {"action":"click","selector":S,"modifiers":["ControlOrMeta"]?}   hold modifiers for Cmd/Ctrl-click, Shift-click ("Alt","Control","ControlOrMeta","Meta","Shift")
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
Prefer data-testid, id, role+name, aria-label; verify every selector against the NEW source code.`;

const PLAN_SHAPE = `{
  "version": 2,
  "title": "Short feature name",
  "startPath": "/path/where/the/demo/starts",
  "setup": [],
  "steps": [
    { "narration": "One or two spoken sentences.", "actions": [ { "action": "highlight", "selector": "#thing" } ] }
  ]
}`;

const SYSTEM = `You write scripts for short narrated screen-recorded product demos of web UI changes.
You may read the repository (list_files, read_file, search) to find routes and exact selectors. Be economical.
Your final answer is ONLY a JSON object, no prose and no code fences.`;

export interface PlanRequest {
  planner: Planner;
  repo: string;
  change: Change;
  baseUrl: string;
  hint?: string;
  stages?: Record<string, string>;
  log: (line: string) => void;
}

export async function planDemo(r: PlanRequest): Promise<Plan> {
  const stages = r.stages && Object.keys(r.stages).length
    ? `\nStages (pages that host surfaces you cannot visit directly; use them with goto):\n${Object.entries(r.stages).map(([n, p]) => `  ${n}: ${p}`).join('\n')}\n`
    : '';
  const prompt = `Plan a Demo that introduces what this Change adds, as the user would experience it.
The Target App runs at ${r.baseUrl}. The repository is your working directory.
${r.hint ? `\nDirection from the author: ${r.hint}\n` : ''}${stages}
Changed files: ${r.change.files.join(', ')}
<diff range="${r.change.range}">
${r.change.diff}
</diff>

Return JSON shaped like:
${PLAN_SHAPE}
${ACTIONS_SPEC}
Rules:
- 4 to 10 Steps. Narration: friendly, present tense, at most ~25 words, user value not code. The first Step introduces the feature.
- A Step may have several actions, or none (narration only). Use "setup" only for preparation the viewer must not see (e.g. dismissing a cookie banner).
- Only demo what the Change adds or changes, in a natural user flow. Undo changes to saved data before the end if the demo makes any.`;
  const text = await r.planner.run({ system: SYSTEM, prompt, cwd: r.repo, log: r.log });
  return validatePlan(extractJson(text));
}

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
