//! What the planner is asked: write a Plan from a Change or a Brief, write Narration lines,
//! or Repair one failing Step or the Setup. Port of `author.ts`.

use std::collections::BTreeMap;
use std::path::Path;

use d2d_types::device::{AppConfig, Platform};
use d2d_types::plan::{Action, Fingerprint, Plan, Step, WaitCondition, extract_json, validate_plan};
use d2d_types::util::{Cancel, Log};
use d2d_types::{Error, Result};
use serde_json::Value;

use crate::change::Change;
use crate::js::js_number;
use crate::planner::{Planner, PlannerRequest};

const ACTIONS_SPEC: &str = r##"Actions (each Step's "actions" run in order while its narration plays):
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
Prefer data-testid, id, role+name, aria-label."##;

const ANDROID_ACTIONS_SPEC: &str = r##"The Plan films an Android app on a phone, not a web page. Actions (each Step's "actions" run in order while its narration plays):
  {"action":"goto","path":"/route"}                         open a deep link (the app's URL scheme), or "" for the launch screen
  {"action":"click","selector":S,"double":true?}            tap
  {"action":"fill","selector":S,"value":"text"}             tap the field, clear it, type the value (ASCII only)
  {"action":"press","key":"Back"|"Home"|"Enter"|"Tab"|"Backspace","selector":S?}   one key, no combinations
  {"action":"scroll","selector":S?,"by":px?}                swipe until S is on screen, or swipe the content up by px
  {"action":"highlight","selector":S}                       ring a view without touching it
  {"action":"drag","selector":S,"to":S2}                    long-press S and drop it on S2
  {"action":"wait","seconds":n} | {"action":"wait","until":"narration"}
  {"action":"waitUntil","until":"visible"|"hidden"|"text","value":S|"text","timeout":s?,"cut":true}
There is no hover, no select, no modifiers and no URL on a phone.
Optional on view actions: "at":[fx,fy] (point within the view, fractions), "waitFor":S (selector that must appear afterwards).
Selectors S: id=resource_id (Android view id, without the package), desc=content description, text="Exact visible text", text=part of a text,
role=button[name="Pay"] (roles: button, textbox, checkbox, switch, radio, slider, img, text, list), class=Button; "A >> B" finds B inside A, "A >> nth=1" the second match.
Prefer id=, then desc= and role+name. For Jetpack Compose, testTag shows as id= only when testTagsAsResourceId is on; otherwise use text= or desc=."##;

/// The Actions the planner may write for `platform`.
pub fn actions_spec(platform: Platform) -> &'static str {
    match platform {
        Platform::Android => ANDROID_ACTIONS_SPEC,
        Platform::Web | Platform::Ios => ACTIONS_SPEC,
    }
}

/// Where the Target App is, as the prompt says it.
fn target_line(base_url: &str, app: Option<&AppConfig>) -> String {
    match app.filter(|a| a.platform.is_native()) {
        Some(a) => format!(
            "The Target App is the {} app {} (deep-link scheme: {}).",
            a.platform.name(),
            a.id,
            a.scheme.as_deref().unwrap_or("none, so goto only takes \"\"")
        ),
        None => format!("The Target App runs at {base_url}."),
    }
}

const PLAN_SHAPE: &str = r##"{
  "version": 2,
  "title": "Short feature name",
  "startPath": "/path/where/the/demo/starts",
  "setup": [],
  "steps": [
    { "narration": "One or two spoken sentences.", "actions": [ { "action": "highlight", "selector": "#thing" } ] }
  ]
}"##;

const SYSTEM: &str = r##"You write scripts for short narrated screen-recorded product demos of web apps.
You may read the working directory (list_files, read_file, search) to find routes and exact selectors. Be economical.
Your final answer is ONLY a JSON object, no prose and no code fences."##;

const RULES: &str = r##"Rules:
- 4 to 10 Steps. Narration: friendly, present tense, at most ~25 words, user value not code. The first Step introduces the feature.
- A Step may have several actions, or none (narration only). Use "setup" only for preparation the viewer must not see (e.g. dismissing a cookie banner)."##;

const NARRATION_SYSTEM: &str = r##"You write the spoken lines of short narrated screen-recorded product demos.
You may read the repository to understand the feature. Your final answer is ONLY a JSON object, no prose and no code fences."##;

/// What `plan_demo` plans from. A Change is preferred; without one, `brief` says what to show.
pub struct PlanRequest<'a> {
    pub planner: &'a dyn Planner,
    pub repo: &'a Path,
    /// The code difference to demo; without one, `brief` says what to show.
    pub change: Option<&'a Change>,
    /// What to show (GLOSSARY: Brief), when there is no Change.
    pub brief: Option<&'a str>,
    /// Accessibility snapshots of the start page and the pages it links to, so a Brief's selectors and paths come
    /// from the app as it is.
    pub page: Option<&'a str>,
    pub base_url: &'a str,
    /// A native app, when the Demo films one instead of a web page (ADR 0013).
    pub app: Option<&'a AppConfig>,
    pub hint: Option<&'a str>,
    pub stages: Option<&'a BTreeMap<String, String>>,
    pub log: &'a Log,
    pub cancel: &'a Cancel,
}

/// Plans a Demo from a Change, or from a Brief when there is no Change. The answer is validated
/// as a whole Plan; there is no retry, so a malformed answer fails the request.
pub fn plan_demo(r: &PlanRequest<'_>) -> Result<Plan> {
    let brief = r.brief.map(str::trim).unwrap_or("");
    if r.change.is_none() && brief.is_empty() {
        return Err(Error("Planning needs a Change or a Brief".into()));
    }
    let stages = stages_block(r.stages);
    let hint = match r.hint {
        Some(h) if !h.is_empty() => format!("\nDirection from the author: {h}\n"),
        _ => String::new(),
    };
    let platform = r.app.map_or(Platform::Web, |a| a.platform);
    let prompt = match r.change {
        Some(change) => change_prompt(&target_line(r.base_url, r.app), change, &hint, &stages, platform),
        None => brief_prompt(r, brief, &hint, &stages),
    };
    let text = r.planner.run(&PlannerRequest {
        system: SYSTEM,
        prompt: &prompt,
        cwd: r.repo,
        log: r.log,
        cancel: r.cancel,
    })?;
    let mut answer = extract_json(&text)?;
    if platform.is_native()
        && let Some(o) = answer.as_object_mut()
    {
        o.insert("platform".into(), Value::String(platform.name().into()));
    }
    validate_plan(&answer, false)
}

fn stages_block(stages: Option<&BTreeMap<String, String>>) -> String {
    match stages {
        Some(s) if !s.is_empty() => {
            let lines: Vec<String> = s.iter().map(|(n, p)| format!("  {n}: {p}")).collect();
            format!(
                "\nStages (pages that host surfaces you cannot visit directly; use them with goto):\n{}\n",
                lines.join("\n")
            )
        }
        _ => String::new(),
    }
}

fn change_prompt(target: &str, c: &Change, hint: &str, stages: &str, platform: Platform) -> String {
    let actions = actions_spec(platform);
    format!(
        r##"Plan a Demo that introduces what this Change adds, as the user would experience it.
{target} The repository is your working directory.
{hint}{stages}
Changed files: {files}
<diff range="{range}">
{diff}
</diff>

Return JSON shaped like:
{PLAN_SHAPE}
{actions}
Verify every selector against the NEW source code.
{RULES}
- Only demo what the Change adds or changes, in a natural user flow. Undo changes to saved data before the end if the demo makes any."##,
        files = c.files.join(", "),
        range = c.range,
        diff = c.diff,
    )
}

fn brief_prompt(r: &PlanRequest<'_>, brief: &str, hint: &str, stages: &str) -> String {
    let page = match r.page {
        Some(p) if !p.is_empty() => format!(
            "\nThe start page as it is now, then the pages it links to (accessibility snapshots; links show their /url):\n<page>\n{p}\n</page>\n"
        ),
        _ => String::new(),
    };
    let platform = r.app.map_or(Platform::Web, |a| a.platform);
    let actions = actions_spec(platform);
    let target = target_line(r.base_url, r.app);
    format!(
        r##"Plan a Demo of what the author describes, on the Target App as it is now. There is no code change.
{target} Your working directory is the project folder; it may hold the app's source code, or nothing but its config.

What to show (the author's Brief): {brief}
{hint}{stages}{page}
Return JSON shaped like:
{PLAN_SHAPE}
{actions}
Take selectors and goto paths from the page snapshots (role=…[name="…"], text=…, link /url values) or, when the folder holds the source, from the code.
A selector only works on the page whose snapshot shows it: reach that page first, by clicking its link or with goto.
Only use pages you can see in the snapshots or find in the source; do not invent routes.
{RULES}
- Follow the Brief in a natural user flow. Undo changes to saved data before the end if the demo makes any."##,
    )
}

/// One spoken Narration line for a Step.
#[derive(Clone, Debug, PartialEq)]
pub struct Narration {
    /// 0-based Step index.
    pub step: usize,
    pub text: String,
}

/// What `draft_narration` writes lines for.
pub struct NarrationRequest<'a> {
    pub planner: &'a dyn Planner,
    pub repo: &'a Path,
    pub plan: &'a Plan,
    /// Steps (0-based) to write a Narration line for.
    pub steps: &'a [usize],
    /// Accessibility snapshot of the Live Page, when one is open.
    pub snapshot: Option<&'a str>,
    pub log: &'a Log,
    pub cancel: &'a Cancel,
}

/// One Narration line per requested Step, written from its Actions and, when open, the Live Page.
/// Every requested Step must come back with text, or the whole call fails.
pub fn draft_narration(r: &NarrationRequest<'_>) -> Result<Vec<Narration>> {
    let steps = r
        .plan
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mark = if r.steps.contains(&i) { "WRITE" } else { "keep" };
            let actions: Vec<String> = s.actions.iter().map(action_words).collect();
            let actions = if actions.is_empty() {
                "(no actions)".to_string()
            } else {
                actions.join("; ")
            };
            format!("Step {i} [{mark}] narration: {}\n  actions: {actions}", json_str(&s.narration))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let snapshot = match r.snapshot {
        Some(s) if !s.is_empty() => {
            format!("\nThe page as it looks now (accessibility snapshot):\n{s}\n")
        }
        _ => String::new(),
    };
    let prompt = format!(
        r##"Write the spoken Narration for Steps of a short narrated product Demo titled {title}.
It starts at {start}. Each Step is one Narration line spoken while its actions are shown.

{steps}
{snapshot}
For every Step marked WRITE, write one line: friendly, present tense, at most 2 sentences and ~25 words, about what the
viewer gains, not the clicks; continue naturally from the neighbouring Steps. Do not change Steps marked keep.
Return JSON shaped like: {{"narrations":[{{"step":0,"text":"..."}}]}}"##,
        title = json_str(&r.plan.title),
        start = r.plan.start_path,
    );
    let text = r.planner.run(&PlannerRequest {
        system: NARRATION_SYSTEM,
        prompt: &prompt,
        cwd: r.repo,
        log: r.log,
        cancel: r.cancel,
    })?;
    let answer = extract_json(&text)?;
    let Some(list) = answer
        .as_object()
        .and_then(|o| o.get("narrations"))
        .and_then(Value::as_array)
    else {
        return Err(Error("The planner answered without \"narrations\"".into()));
    };
    let mut lines: BTreeMap<usize, String> = BTreeMap::new();
    for n in list {
        let Some(o) = n.as_object() else { continue };
        // JS compares `step` as a number, so `1.0` matches Step 1; reject fractions and negatives.
        let step = o
            .get("step")
            .and_then(Value::as_f64)
            .filter(|v| v.fract() == 0.0 && *v >= 0.0)
            .map(|v| v as usize);
        let Some(text) = o.get("text").and_then(Value::as_str) else { continue };
        let Some(step) = step else { continue };
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() && r.steps.contains(&step) {
            lines.insert(step, text);
        }
    }
    let missing: Vec<String> = r
        .steps
        .iter()
        .filter(|s| !lines.contains_key(s))
        .map(|s| (s + 1).to_string())
        .collect();
    if !missing.is_empty() {
        return Err(Error(format!(
            "The planner wrote no Narration for Step {}",
            missing.join(", ")
        )));
    }
    Ok(r.steps
        .iter()
        .map(|&step| Narration {
            step,
            text: lines.get(&step).cloned().unwrap_or_default(),
        })
        .collect())
}

/// A JSON string literal, escaped as `JSON.stringify` would for these prompts.
fn json_str(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

/// What an Action does, in the words a viewer would use: Fingerprint name/text, never a selector alone.
fn action_words(a: &Action) -> String {
    let what = match fingerprint_of(a) {
        Some(fp) => {
            let label = [fp.role.as_deref(), fp.name.as_deref().or(fp.text.as_deref())]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if label.is_empty() { fp.tag.clone() } else { label }
        }
        None => a.selector().unwrap_or("").to_string(),
    };
    match a {
        Action::Goto { path } => format!("go to {path}"),
        Action::Fill { value, .. } => format!("type \"{value}\" into {what}"),
        Action::Select { value, .. } => format!("choose \"{value}\" in {what}"),
        Action::Press { key, .. } => {
            if what.is_empty() {
                format!("press {key}")
            } else {
                format!("press {key} in {what}")
            }
        }
        Action::Drag { to, to_fingerprint, .. } => {
            let target = to_fingerprint
                .as_ref()
                .and_then(|f| f.name.clone())
                .unwrap_or_else(|| to.clone());
            format!("drag {what} onto {target}")
        }
        Action::Wait { seconds, until, .. } => {
            if until.as_deref() == Some("narration") {
                "pause until the narration ends".to_string()
            } else {
                format!("wait {}s", js_number(seconds.unwrap_or(0.0)))
            }
        }
        Action::WaitUntil { until, value, .. } => {
            let value = value
                .as_deref()
                .filter(|v| !v.is_empty())
                .map(|v| format!(" {v}"))
                .unwrap_or_default();
            format!("wait until {}{value}", condition_name(*until))
        }
        Action::Scroll { .. } => {
            if what.is_empty() {
                "scroll".to_string()
            } else {
                format!("scroll to {what}")
            }
        }
        other => format!("{} {what}", other.name()),
    }
}

fn fingerprint_of(a: &Action) -> Option<&Fingerprint> {
    match a {
        Action::Click { fingerprint, .. }
        | Action::Hover { fingerprint, .. }
        | Action::Highlight { fingerprint, .. }
        | Action::Fill { fingerprint, .. }
        | Action::Select { fingerprint, .. }
        | Action::Press { fingerprint, .. }
        | Action::Scroll { fingerprint, .. }
        | Action::Drag { fingerprint, .. } => fingerprint.as_ref(),
        _ => None,
    }
}

fn condition_name(c: WaitCondition) -> &'static str {
    match c {
        WaitCondition::Visible => "visible",
        WaitCondition::Hidden => "hidden",
        WaitCondition::Text => "text",
        WaitCondition::Url => "url",
        WaitCondition::NetworkIdle => "network-idle",
    }
}

/// What `rewrite_plan` changes a Plan by.
pub struct RewriteRequest<'a> {
    pub planner: &'a dyn Planner,
    pub repo: &'a Path,
    pub plan: &'a Plan,
    /// What the author wants changed, in their words (GLOSSARY: Rewrite), e.g. "skip Step 3".
    pub say: &'a str,
    pub base_url: &'a str,
    pub app: Option<&'a AppConfig>,
    /// Accessibility snapshot of the Target App, when one could be taken: new Actions need real selectors.
    pub snapshot: Option<&'a str>,
    pub log: &'a Log,
    pub cancel: &'a Cancel,
}

/// A Rewrite: the Plan changed the way the author says, and nothing else. The answer is validated as a whole Plan.
/// Actions that come back as they went keep their Fingerprints, so untouched Steps stay as they were filmed.
pub fn rewrite_plan(r: &RewriteRequest<'_>) -> Result<Plan> {
    let say = r.say.trim();
    if say.is_empty() {
        return Err(Error("Say what to change, e.g. \"skip Step 3\"".into()));
    }
    let numbered = r
        .plan
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| format!("Step {}: {}", i + 1, json_str(&s.narration)))
        .collect::<Vec<_>>()
        .join("\n");
    let snapshot = match r.snapshot {
        Some(s) if !s.is_empty() => {
            format!("\nThe Target App as it is now (accessibility snapshots):\n<page>\n{s}\n</page>\n")
        }
        _ => String::new(),
    };
    let prompt = format!(
        r##"Change this Demo Plan the way its author asks. Change only what they ask for.
{target} Your working directory is the project folder; it may hold the app's source code.

The author says: {say}

The author counts Steps from 1, as listed here:
{numbered}

The Plan:
{plan_json}
{snapshot}
{actions}
Rules:
- Copy every Step, Action and Narration the author did not ask to change exactly as it is, in the same order.
- When the author asks for a new Action, take its selector from the snapshot or the source; do not invent one.
- When a removed Step did something later Steps depend on (opening a page, filling a field), keep that Action in a
  neighbouring Step so the Plan still plays.
- Narration: friendly, present tense, at most ~25 words. Rewrite a line only when the author asks, or when the
  change makes it untrue.
Return ONLY the whole changed Plan as a JSON object, in the same shape."##,
        target = target_line(r.base_url, r.app),
        plan_json = for_prompt(r.plan)?,
        actions = actions_spec(r.plan.platform()),
    );
    let text = r.planner.run(&PlannerRequest {
        system: SYSTEM,
        prompt: &prompt,
        cwd: r.repo,
        log: r.log,
        cancel: r.cancel,
    })?;
    let mut answer = extract_json(&text)?;
    // What the author cannot change by talking: the Plan's version and what it films.
    let before = serde_json::to_value(r.plan)?;
    if let Some(o) = answer.as_object_mut() {
        for key in ["version", "platform"] {
            match before.get(key) {
                Some(v) => o.insert(key.into(), v.clone()),
                None => o.remove(key),
            };
        }
    }
    restore_fingerprints(&mut answer, &before);
    validate_plan(&answer, false)
}

/// Puts back the Fingerprints `for_prompt` took out, on every Action that came back unchanged.
fn restore_fingerprints(answer: &mut Value, before: &Value) {
    let mut lists: Vec<&Value> = before.get("setup").into_iter().collect();
    for s in before.get("steps").and_then(Value::as_array).into_iter().flatten() {
        lists.extend(s.get("actions"));
    }
    let mut known: Vec<(Value, &Value)> = Vec::new();
    for a in lists.into_iter().filter_map(Value::as_array).flatten() {
        let mut bare = a.clone();
        strip_fingerprints(&mut bare);
        if bare != *a {
            known.push((bare, a));
        }
    }
    let restore = |list: Option<&mut Value>| {
        for a in list.and_then(Value::as_array_mut).into_iter().flatten() {
            strip_fingerprints(a);
            if let Some((_, original)) = known.iter().find(|(bare, _)| bare == a) {
                *a = (*original).clone();
            }
        }
    };
    restore(answer.get_mut("setup"));
    for s in answer.get_mut("steps").and_then(Value::as_array_mut).into_iter().flatten() {
        restore(s.get_mut("actions"));
    }
}

/// A failing Step or the Setup, as the Repairer sees it. `step` is -1 for the Setup.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub step: i64,
    /// 0-based index of the failing Action within the Step (or Setup).
    pub action: usize,
    pub error: String,
    pub url: String,
    /// Accessibility tree at the failure.
    pub observation: String,
}

/// What a Repair replaces: one Step, or the whole Setup.
#[derive(Clone, Debug, PartialEq)]
pub enum Repair {
    Step(Step),
    Setup(Vec<Action>),
}

/// Proposes a fix for a failing Step or the Setup. Implementations return a validated value.
pub trait Repairer {
    fn repair(&self, plan: &Plan, failure: &Failure) -> Result<Repair>;
}

/// A Repairer that asks the planner, reading the repository as its working directory.
pub fn planner_repairer<'a>(
    planner: &'a dyn Planner,
    repo: &'a Path,
    base_url: &'a str,
    log: &'a Log,
    cancel: &'a Cancel,
) -> Box<dyn Repairer + 'a> {
    Box::new(PlannerRepairer {
        planner,
        repo,
        base_url,
        log,
        cancel,
    })
}

struct PlannerRepairer<'a> {
    planner: &'a dyn Planner,
    repo: &'a Path,
    base_url: &'a str,
    log: &'a Log,
    cancel: &'a Cancel,
}

impl Repairer for PlannerRepairer<'_> {
    fn repair(&self, plan: &Plan, f: &Failure) -> Result<Repair> {
        let what = if f.step < 0 {
            "the Setup".to_string()
        } else {
            format!("Step {} (steps[{}])", f.step + 1, f.step)
        };
        let iframe_hint = if f.observation.starts_with('(') {
            ""
        } else {
            " (or the iframe the selector points into)"
        };
        let answer = if f.step < 0 {
            r#"{"setup": [ ...actions ]}"#
        } else {
            r#"{"step": {"narration": "...", "actions": [ ... ]}}"#
        };
        let prompt = format!(
            r##"Filming this Plan failed in {what}, action {action}.
Error: {error}
Page URL at the failure: {url}
The Target App runs at {base_url}. The repository is your working directory; read the source if the page alone does not explain it.

Plan:
{plan_json}

Accessibility tree of the page{iframe_hint} at the failure:
{observation}

Fix {what} so it works on the page as it is. Keep the narration unless it describes something that cannot be shown.
{actions}
Return ONLY JSON: {answer}"##,
            action = f.action + 1,
            error = f.error,
            url = f.url,
            base_url = self.base_url,
            plan_json = for_prompt(plan)?,
            observation = f.observation,
            actions = actions_spec(plan.platform()),
        );
        let text = self.planner.run(&PlannerRequest {
            system: SYSTEM,
            prompt: &prompt,
            cwd: self.repo,
            log: self.log,
            cancel: self.cancel,
        })?;
        let answer = extract_json(&text)?;
        let out = answer.as_object();
        let mut candidate = serde_json::to_value(plan)?;
        if f.step < 0 {
            let setup = out
                .and_then(|o| o.get("setup"))
                .and_then(Value::as_array)
                .ok_or_else(|| Error("Repair answer has no \"setup\" array".into()))?;
            if let Some(obj) = candidate.as_object_mut() {
                obj.insert("setup".into(), Value::Array(setup.clone()));
            }
            let validated = validate_plan(&candidate, false)?;
            return Ok(Repair::Setup(validated.setup.unwrap_or_default()));
        }
        let step = out
            .and_then(|o| o.get("step"))
            .filter(|v| v.is_object())
            .ok_or_else(|| Error("Repair answer has no \"step\" object".into()))?;
        // Validation runs on the whole Plan, so the replaced Step is checked in context.
        let idx = usize::try_from(f.step)
            .map_err(|_| Error(format!("Failure names no Step: {}", f.step)))?;
        let slot = candidate
            .get_mut("steps")
            .and_then(Value::as_array_mut)
            .and_then(|s| s.get_mut(idx))
            .ok_or_else(|| Error(format!("Repair targets {what}, which is not in the Plan")))?;
        *slot = step.clone();
        let validated = validate_plan(&candidate, false)?;
        validated
            .steps
            .into_iter()
            .nth(idx)
            .map(Repair::Step)
            .ok_or_else(|| Error(format!("Repair targets {what}, which is not in the Plan")))
    }
}

/// Plan JSON without Fingerprints: they are noise to the planner.
fn for_prompt(plan: &Plan) -> Result<String> {
    let mut v = serde_json::to_value(plan)?;
    strip_fingerprints(&mut v);
    Ok(serde_json::to_string_pretty(&v)?)
}

fn strip_fingerprints(v: &mut Value) {
    match v {
        Value::Object(map) => {
            map.remove("fingerprint");
            map.remove("toFingerprint");
            for x in map.values_mut() {
                strip_fingerprints(x);
            }
        }
        Value::Array(items) => {
            for x in items {
                strip_fingerprints(x);
            }
        }
        _ => {}
    }
}
