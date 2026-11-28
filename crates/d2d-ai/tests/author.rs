//! Author flows (`plan_demo`, `draft_narration`, the Repairer) against a scripted fake planner.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;

use d2d_ai::author::{
    Failure, NarrationRequest, PlanRequest, Repair, draft_narration, plan_demo, planner_repairer,
};
use d2d_ai::change::Change;
use d2d_ai::planner::{Planner, PlannerRequest};
use d2d_types::config::PlannerProviderId;
use d2d_types::plan::{Plan, validate_plan};
use d2d_types::util::{Cancel, null_log};
use d2d_types::Result;
use serde_json::json;

/// Returns scripted answers in order and records each prompt it was sent.
struct Scripted {
    answers: Mutex<VecDeque<String>>,
    prompts: Mutex<Vec<String>>,
}

impl Scripted {
    fn new(answers: &[&str]) -> Scripted {
        Scripted {
            answers: Mutex::new(answers.iter().map(|s| s.to_string()).collect()),
            prompts: Mutex::new(Vec::new()),
        }
    }
}

impl Planner for Scripted {
    fn id(&self) -> PlannerProviderId {
        PlannerProviderId::ClaudeCode
    }

    fn run(&self, req: &PlannerRequest<'_>) -> Result<String> {
        self.prompts.lock().expect("lock").push(req.prompt.to_string());
        let next = self.answers.lock().expect("lock").pop_front();
        Ok(next.unwrap_or_else(|| "{}".to_string()))
    }
}

fn valid_plan() -> Plan {
    validate_plan(
        &json!({
            "version": 2,
            "title": "Export",
            "startPath": "/",
            "steps": [
                { "narration": "Open the report.", "actions": [ { "action": "goto", "path": "/report" } ] },
                { "narration": "Export it.", "actions": [ { "action": "click", "selector": "#export" } ] }
            ]
        }),
        false,
    )
    .expect("fixture plan is valid")
}

fn plan_request<'a>(planner: &'a dyn Planner, change: Option<&'a Change>, brief: Option<&'a str>, log: &'a d2d_types::util::Log, cancel: &'a Cancel) -> PlanRequest<'a> {
    PlanRequest {
        planner,
        repo: Path::new("."),
        change,
        brief,
        page: None,
        base_url: "http://localhost:3000",
        app: None,
        hint: None,
        stages: None,
        log,
        cancel,
    }
}

#[test]
fn planning_needs_a_change_or_a_brief() {
    let planner = Scripted::new(&[]);
    let log = null_log();
    let cancel = Cancel::default();
    let err = plan_demo(&plan_request(&planner, None, Some("   "), &log, &cancel)).expect_err("blank brief");
    assert_eq!(err.0, "Planning needs a Change or a Brief");
    assert!(planner.prompts.lock().expect("lock").is_empty(), "no planner call without input");
}

#[test]
fn a_brief_is_planned_on_the_live_app_and_the_answer_is_validated() {
    let answer = json!({
        "version": 2,
        "title": "Export",
        "startPath": "/",
        "steps": [ { "narration": "Export it.", "actions": [ { "action": "click", "selector": "#export" } ] } ]
    })
    .to_string();
    let planner = Scripted::new(&[&answer]);
    let log = null_log();
    let cancel = Cancel::default();
    let plan = plan_demo(&plan_request(&planner, None, Some("  Show the export button  "), &log, &cancel)).expect("plan");
    assert_eq!(plan.title, "Export");
    assert_eq!(plan.steps.len(), 1);
    let prompts = planner.prompts.lock().expect("lock");
    assert!(prompts[0].contains("What to show (the author's Brief): Show the export button\n"), "prompt: {}", prompts[0]);
    assert!(prompts[0].contains("http://localhost:3000"));
}

#[test]
fn an_invalid_plan_answer_fails_without_retry() {
    let planner = Scripted::new(&[r#"{"version":2,"title":"X"}"#]);
    let log = null_log();
    let cancel = Cancel::default();
    let _ = plan_demo(&plan_request(&planner, None, Some("show it"), &log, &cancel)).expect_err("no steps");
    assert_eq!(planner.prompts.lock().expect("lock").len(), 1, "planDemo has no retry in the TS either");
}

#[test]
fn narration_is_written_for_requested_steps_only_and_whitespace_is_collapsed() {
    let plan = valid_plan();
    let answer = r#"{"narrations":[{"step":1.0,"text":"  Click   the\nexport button. "}]}"#;
    let planner = Scripted::new(&[answer]);
    let log = null_log();
    let cancel = Cancel::default();
    let out = draft_narration(&NarrationRequest {
        planner: &planner,
        repo: Path::new("."),
        plan: &plan,
        steps: &[1],
        snapshot: None,
        log: &log,
        cancel: &cancel,
    })
    .expect("narration");
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].step, 1);
    assert_eq!(out[0].text, "Click the export button.");
    let prompts = planner.prompts.lock().expect("lock");
    assert!(prompts[0].contains("Step 0 [keep] narration: \"Open the report.\""), "prompt: {}", prompts[0]);
    assert!(prompts[0].contains("Step 1 [WRITE]"));
}

#[test]
fn a_missing_narration_names_the_steps_it_lacks() {
    let plan = valid_plan();
    let planner = Scripted::new(&[r#"{"narrations":[{"step":0,"text":"Open it."}]}"#]);
    let log = null_log();
    let cancel = Cancel::default();
    let err = draft_narration(&NarrationRequest {
        planner: &planner,
        repo: Path::new("."),
        plan: &plan,
        steps: &[0, 1],
        snapshot: None,
        log: &log,
        cancel: &cancel,
    })
    .expect_err("step 2 has no text");
    assert_eq!(err.0, "The planner wrote no Narration for Step 2");
}

#[test]
fn a_narration_answer_without_the_list_is_refused() {
    let plan = valid_plan();
    let planner = Scripted::new(&[r#"{"lines":[]}"#]);
    let log = null_log();
    let cancel = Cancel::default();
    let err = draft_narration(&NarrationRequest {
        planner: &planner,
        repo: Path::new("."),
        plan: &plan,
        steps: &[0],
        snapshot: None,
        log: &log,
        cancel: &cancel,
    })
    .expect_err("no narrations array");
    assert_eq!(err.0, "The planner answered without \"narrations\"");
}

#[test]
fn action_words_describe_each_action_in_plain_terms() {
    let plan = validate_plan(
        &json!({
            "version": 2,
            "title": "Words",
            "startPath": "/",
            "steps": [ { "narration": "Do many things.", "actions": [
                { "action": "fill", "selector": "#email", "value": "a@b" },
                { "action": "press", "key": "Enter" },
                { "action": "wait", "seconds": 2 },
                { "action": "wait", "until": "narration" },
                { "action": "waitUntil", "until": "text", "value": "hello" },
                { "action": "goto", "path": "/x" },
                { "action": "click", "selector": "#go" }
            ] } ]
        }),
        false,
    )
    .expect("fixture plan");
    let planner = Scripted::new(&[r#"{"narrations":[{"step":0,"text":"Done."}]}"#]);
    let log = null_log();
    let cancel = Cancel::default();
    draft_narration(&NarrationRequest {
        planner: &planner,
        repo: Path::new("."),
        plan: &plan,
        steps: &[0],
        snapshot: None,
        log: &log,
        cancel: &cancel,
    })
    .expect("narration");
    let prompts = planner.prompts.lock().expect("lock");
    let want = "actions: type \"a@b\" into #email; press Enter; wait 2s; pause until the narration ends; wait until text hello; go to /x; click #go";
    assert!(prompts[0].contains(want), "prompt: {}", prompts[0]);
}

#[test]
fn a_repaired_step_replaces_only_that_step() {
    let plan = valid_plan();
    let answer = r##"{"step":{"narration":"Export it now.","actions":[{"action":"click","selector":"#export-2"}]}}"##;
    let planner = Scripted::new(&[answer]);
    let log = null_log();
    let cancel = Cancel::default();
    let failure = Failure {
        step: 1,
        action: 0,
        error: "no such element".into(),
        url: "http://localhost:3000/report".into(),
        observation: "- button \"Export\"".into(),
    };
    let repairer = planner_repairer(&planner, Path::new("."), "http://localhost:3000", &log, &cancel);
    match repairer.repair(&plan, &failure).expect("repair") {
        Repair::Step(step) => {
            assert_eq!(step.narration, "Export it now.");
            assert_eq!(step.actions.len(), 1);
        }
        other => panic!("expected a Step repair, got {other:?}"),
    }
    let prompts = planner.prompts.lock().expect("lock");
    assert!(prompts[0].contains("Filming this Plan failed in Step 2 (steps[1]), action 1."), "prompt: {}", prompts[0]);
    assert!(!prompts[0].contains("fingerprint"), "fingerprints are stripped from the Plan JSON");
}

#[test]
fn a_repaired_setup_returns_the_new_setup_actions() {
    let plan = valid_plan();
    let planner = Scripted::new(&[r#"{"setup":[{"action":"press","key":"Escape"}]}"#]);
    let log = null_log();
    let cancel = Cancel::default();
    let failure = Failure {
        step: -1,
        action: 0,
        error: "banner blocks".into(),
        url: "http://localhost:3000/".into(),
        observation: "(no snapshot)".into(),
    };
    let repairer = planner_repairer(&planner, Path::new("."), "http://localhost:3000", &log, &cancel);
    match repairer.repair(&plan, &failure).expect("repair") {
        Repair::Setup(actions) => assert_eq!(actions.len(), 1),
        other => panic!("expected a Setup repair, got {other:?}"),
    }
}

#[test]
fn a_repair_for_a_step_the_plan_lacks_is_an_explicit_error() {
    let plan = valid_plan();
    let planner = Scripted::new(&[r#"{"step":{"narration":"x","actions":[]}}"#]);
    let log = null_log();
    let cancel = Cancel::default();
    let failure = Failure { step: 7, action: 0, error: "e".into(), url: String::new(), observation: String::new() };
    let repairer = planner_repairer(&planner, Path::new("."), "http://localhost:3000", &log, &cancel);
    let err = repairer.repair(&plan, &failure).expect_err("no step 7");
    assert!(err.0.contains("not in the Plan"), "error: {}", err.0);
}
