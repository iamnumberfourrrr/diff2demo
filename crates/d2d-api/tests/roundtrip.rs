//! Each sample is the shape the TypeScript server sends or accepts. A value that survives
//! `from_str` then `to_value` unchanged proves camelCase, tags and optional/null fields are byte-compatible.

use d2d_api::body::*;
use d2d_api::*;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

fn round<T: Serialize + DeserializeOwned>(sample: Value) -> T {
    let typed: T = serde_json::from_value(sample.clone()).unwrap_or_else(|e| panic!("{e}: {sample}"));
    assert_eq!(serde_json::to_value(&typed).unwrap(), sample);
    typed
}

fn plan() -> Value {
    json!({
        "version": 2, "title": "Task priorities", "startPath": "/",
        "setup": [{"action": "goto", "path": "/login"}],
        "steps": [{"narration": "Open the board.", "actions": [{"action": "click", "selector": "text=Board"}]}]
    })
}

fn summary() -> Value {
    json!({
        "id": "d1", "projectId": "p1", "title": "Task priorities",
        "change": {"shas": ["abc123"], "subject": "Add priorities"},
        "state": "needs-repair-decision", "updatedAt": "2026-05-01T10:00:00.000Z", "steps": 3,
        "thumbUrl": "/media/d1/shot-0.jpg"
    })
}

#[test]
fn project_summary_with_and_without_config() {
    let with = json!({
        "id": "p1", "name": "todo", "path": "/Users/me/todo", "isGit": true,
        "config": {"url": "http://localhost:3000", "viewport": {"width": 1920, "height": 1080},
                   "browser": {"source": "attach", "endpoint": "auto"},
                   "voice": {"provider": "say", "voice": "Samantha"},
                   "planner": {"provider": "claude-code"}, "repairAttempts": 2},
        "demos": [summary()]
    });
    let p: ProjectSummary = round(with);
    assert_eq!(p.demos[0].state, DemoState::NeedsRepairDecision);
    let none: ProjectSummary = round(json!({
        "id": "p2", "name": "x", "path": "/x", "isGit": false, "config": null,
        "configError": "bad json", "demos": []
    }));
    assert!(none.config.is_none());
}

#[test]
fn project_detail_flattens_summary() {
    let d: ProjectDetail = round(json!({
        "id": "p1", "name": "todo", "path": "/todo", "isGit": true, "config": null, "demos": [],
        "changes": [{"sha": "abc", "subject": "s", "author": "A", "when": "2026-05-01T10:00:00Z",
                     "files": [{"path": "src/a.ts", "added": 3, "removed": 1}]}],
        "uncommitted": [{"path": "b.ts", "added": 1, "removed": 0}],
        "git": {"branch": null, "head": "abc1234", "dirty": 2, "ahead": 0, "behind": 1,
                "branches": [{"name": "main", "remote": false, "current": true},
                             {"name": "origin/x", "remote": true, "current": false}]}
    }));
    assert_eq!(d.summary.id, "p1");
    assert_eq!(d.git.as_ref().unwrap().branch, None);
    round::<ProjectDetail>(json!({
        "id": "p1", "name": "n", "path": "/", "isGit": false, "config": null, "demos": [],
        "changes": [], "uncommitted": [], "git": null
    }));
}

#[test]
fn uncommitted_change_ref() {
    let mut s = summary();
    s["change"] = json!({"shas": [], "subject": "Uncommitted work", "uncommitted": true});
    let d: DemoSummary = round(s);
    assert_eq!(d.change.unwrap().uncommitted, Some(true));
    let mut b = summary();
    b.as_object_mut().unwrap().remove("change");
    b["brief"] = json!("Show the new filter");
    b.as_object_mut().unwrap().remove("thumbUrl");
    round::<DemoSummary>(b);
}

#[test]
fn every_demo_state_name() {
    for s in ["planning", "draft", "recording", "needs-repair-decision", "recorded", "rendering", "rendered", "error"] {
        round::<DemoState>(json!(s));
    }
    for s in ["idle", "pending", "replaying", "replayed", "filming", "filmed", "failed", "not-reached"] {
        round::<StepStatus>(json!(s));
    }
}

fn detail() -> Value {
    let mut v = summary();
    let o = v.as_object_mut().unwrap();
    o.insert("plan".into(), plan());
    o.insert("run".into(), json!({
        "targets": [0, 1], "steps": ["filmed", "failed", "not-reached"], "setup": "passed",
        "failure": {"step": 1, "action": 0, "error": "Timeout", "url": "http://localhost:3000/"},
        "fingerprintFixes": ["step 0: selector updated"],
        "repairs": [{"step": 0, "before": [{"action": "wait", "seconds": 0.5}],
                     "after": {"narration": "n", "actions": []}, "accepted": true}],
        "proposal": {"step": -1, "before": [], "after": [{"action": "goto", "path": "/"}], "by": "claude-code"},
        "passed": false, "at": "2026-05-01T10:00:00.000Z"
    }));
    o.insert("media".into(), json!({
        "shots": ["/media/a.jpg", null],
        "takes": [{"url": "/media/t0.mp4", "length": 4.2, "recordedAt": "2026-05-01T10:00:00Z",
                   "status": "fresh", "drifted": true},
                  {"url": "/media/t1.mp4", "length": 2.0, "recordedAt": "2026-05-01T10:00:00Z",
                   "status": "stale", "reason": "Narration changed"}, null],
        "clips": [{"url": "/media/c0.wav", "duration": 3.5, "narration": "Open the board."}, null, null]
    }));
    o.insert("timeline".into(), json!([{"start": 0.0, "end": 4.5, "duration": 4.5}]));
    o.insert("outputs".into(), json!([{"kind": "demo", "name": "demo.mp4", "url": "/media/demo.mp4", "bytes": 1024}]));
    o.insert("settings".into(), json!({
        "voice": {"provider": "kokoro", "voice": "af_heart"}, "planner": null,
        "browser": {"source": "launch"}, "authProfile": "staging"
    }));
    o.insert("viewport".into(), json!({"width": 1920, "height": 1080}));
    o.insert("startPointSet".into(), json!(true));
    o.insert("error".into(), json!("boom"));
    v
}

#[test]
fn demo_detail_full() {
    let d: DemoDetail = round(detail());
    assert_eq!(d.plan.steps.len(), 1);
    assert!(matches!(d.run.as_ref().unwrap().proposal.as_ref().unwrap().after, StepOrActions::Actions(_)));
    assert!(matches!(d.run.as_ref().unwrap().repairs[0].after, StepOrActions::Step(_)));
    assert_eq!(d.media.takes[1].as_ref().unwrap().status, TakeStatus::Stale);
}

#[test]
fn job_and_server_events() {
    let job = json!({
        "id": "j1", "kind": "record", "projectId": "p1", "demoId": "d1", "label": "Record Step 5",
        "state": "running", "createdAt": "2026-05-01T10:00:00Z", "startedAt": "2026-05-01T10:00:01Z",
        "progress": {"done": 1, "total": 3, "message": "• filming"}, "log": ["a", "b"]
    });
    let j: Job = round(job.clone());
    assert!(j.state.is_active());
    round::<ServerEvent>(json!({"type": "job", "job": job}));
    round::<ServerEvent>(json!({"type": "demo", "demo": detail()}));
    round::<ServerEvent>(json!({"type": "project", "project": {
        "id": "p", "name": "n", "path": "/", "isGit": false, "config": null, "demos": []}}));
    let log: ServerEvent = round(json!({"type": "log", "jobId": "j1", "line": "hello"}));
    assert_eq!(log, ServerEvent::Log { job_id: "j1".into(), line: "hello".into() });
    round::<ServerEvent>(json!({"type": "live", "live": live_view()}));
}

fn live_view() -> Value {
    json!({
        "demoId": "d1", "state": "frozen", "url": "http://localhost:3000/", "viewport": {"width": 1920, "height": 1080},
        "streamUrl": "/api/live/d1/stream", "teach": false, "source": "attach", "error": "x"
    })
}

#[test]
fn live_page_and_instance() {
    round::<LivePageView>(live_view());
    let mut i = live_view();
    i["viewers"] = json!(2);
    i["closesAt"] = json!("2026-05-01T10:10:00Z");
    let inst: LiveInstance = round(i);
    assert_eq!(inst.view.state, LiveState::Frozen);
}

#[test]
fn live_inputs() {
    for sample in [
        json!({"type": "move", "x": 1.5, "y": 2.0}),
        json!({"type": "down", "x": 1.0, "y": 2.0, "button": "left", "clickCount": 2}),
        json!({"type": "up", "x": 1.0, "y": 2.0, "button": "right", "clickCount": 1}),
        json!({"type": "wheel", "x": 1.0, "y": 2.0, "dx": 0.0, "dy": -120.0}),
        json!({"type": "key", "phase": "down", "key": "Enter"}),
        json!({"type": "text", "text": "pasted"}),
    ] {
        round::<LiveInput>(sample);
    }
    round::<LiveInputBody>(json!({"events": [{"type": "key", "phase": "up", "key": "a"}]}));
}

fn target() -> Value {
    json!({
        "box": {"x": 10.0, "y": 20.0, "width": 100.0, "height": 30.0},
        "selector": "role=button[name=\"Save\"]", "alternatives": ["text=Save"],
        "fingerprint": {"role": "button", "name": "Save", "tag": "button",
                        "box": {"x": 10.0, "y": 20.0, "width": 100.0, "height": 30.0}},
        "label": "button \"Save\"", "kind": "select",
        "options": [{"value": "a", "label": "A"}]
    })
}

#[test]
fn live_target_and_result() {
    let t: LiveTarget = round(target());
    assert_eq!(t.kind, TargetKind::Select);
    let r: LiveResult = round(json!({
        "url": "http://x/", "taught": [{"action": "click", "selector": "text=A"}],
        "choose": {"box": {"x": 1.0, "y": 2.0, "width": 3.0, "height": 4.0}, "options": [{"value": "v", "label": "V"}]}
    }));
    assert_eq!(r.taught.len(), 1);
    round::<LiveResult>(json!({"url": "/", "taught": []}));
    // `hover` answers `LiveTarget | null`.
    let none: Option<LiveTarget> = round(Value::Null);
    assert!(none.is_none());
    let acted: Acted = round(json!({"action": {"action": "click", "selector": "text=A"}, "url": "/"}));
    assert_eq!(acted.url, "/");
}

#[test]
fn request_bodies() {
    round::<AddProject>(json!({"path": "/repo"}));
    round::<CreateDemo>(json!({"shas": ["a", "b"], "hint": "focus on filters"}));
    round::<CreateDemo>(json!({"shas": ["a"]}));
    round::<CreateDemo>(json!({"uncommitted": true}));
    round::<CreateDemo>(json!({"brief": "Show it"}));
    let blank: CreateDemo = round(json!({"title": "Blank"}));
    assert_eq!(blank, CreateDemo::Blank { title: "Blank".into() });
    round::<Record>(json!({}));
    round::<Record>(json!({"steps": [0, 2]}));
    round::<Repair>(json!({"accept": false}));
    round::<SetAuthProfile>(json!({"name": null}));
    round::<SetStartPoint>(json!({"authProfile": "staging"}));
    round::<DraftNarration>(json!({"plan": plan()}));
    round::<DraftNarration>(json!({"plan": plan(), "steps": [1]}));
    round::<Narrations>(json!({"narrations": [{"step": 0, "text": "t"}]}));
    round::<Act>(json!({"verb": "drag", "value": "v", "to": {"x": 1.0, "y": 2.0}}));
    round::<Act>(json!({"verb": "highlight"}));
    round::<Replay>(json!({"plan": plan(), "step": -1, "action": 0}));
    round::<StartLogin>(json!({"name": "staging", "url": "http://x"}));
    round::<LoginStarted>(json!({"loginId": "l1"}));
    round::<AuthProfileInfo>(json!({"name": "a", "savedAt": "2026-05-01T10:00:00Z", "origins": ["http://x"]}));
    round::<ClipInfo>(json!({"url": "/c.wav", "duration": 2.5, "narration": "n"}));
}

#[test]
fn api_error() {
    round::<ApiError>(json!({"error": "Plan is invalid", "details": ["steps[0]: narration is required"]}));
    let e: ApiError = round(json!({"error": "nope"}));
    assert!(e.details.is_none());
}
