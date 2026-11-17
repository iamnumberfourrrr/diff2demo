//! Port of `packages/studio/src/lib/run.ts`: what a recording run and the saved Takes say about each Step.
//!
//! Pure, so it is host-tested. Step `-1` is the Setup, which is replayed but never filmed.

use d2d_api::{DemoDetail, RecordRunView, RunFailure, SetupStatus, StepStatus, TakeStatus};

/// The failure still to fix: from the last recording run, unless that run ended well.
pub fn active_failure(run: Option<&RecordRunView>) -> Option<&RunFailure> {
    let run = run?;
    if run.passed == Some(true) {
        return None;
    }
    run.failure.as_ref()
}

/// What a frame shows: what the running job does with it, else what its Take is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameState {
    Idle,
    Pending,
    Replaying,
    Replayed,
    Filming,
    Filmed,
    Failed,
    NotReached,
    Fresh,
    Drifted,
    Stale,
    Missing,
}

/// The tone class of a frame's status word: `frame-status <tone>`.
pub type FrameTone = &'static str;

impl FrameState {
    /// The status word and its tone (`ok`, `bad`, `live`, `fix`, `idle`), as `FRAME_LABEL` in the TS.
    pub fn label(self) -> (&'static str, FrameTone) {
        match self {
            FrameState::Idle | FrameState::Missing => ("Not filmed", "idle"),
            FrameState::Pending => ("Queued", "idle"),
            FrameState::Replaying => ("Replaying", "live"),
            FrameState::Replayed => ("Replayed", "idle"),
            FrameState::Filming => ("Filming", "live"),
            FrameState::Filmed | FrameState::Fresh | FrameState::Drifted => ("Filmed", "ok"),
            FrameState::Failed => ("Failed", "bad"),
            FrameState::NotReached => ("Not reached", "idle"),
            FrameState::Stale => ("Changed", "fix"),
        }
    }
}

fn from_status(status: StepStatus) -> FrameState {
    match status {
        StepStatus::Idle => FrameState::Idle,
        StepStatus::Pending => FrameState::Pending,
        StepStatus::Replaying => FrameState::Replaying,
        StepStatus::Replayed => FrameState::Replayed,
        StepStatus::Filming => FrameState::Filming,
        StepStatus::Filmed => FrameState::Filmed,
        StepStatus::Failed => FrameState::Failed,
        StepStatus::NotReached => FrameState::NotReached,
    }
}

/// `recording`: a record job holds the Demo, so the run's per-Step status wins over the saved Take.
pub fn frame_state(demo: &DemoDetail, step: i32, recording: bool) -> FrameState {
    let run = demo.run.as_ref();
    let failure = active_failure(run);
    if step < 0 {
        if let (true, Some(run)) = (recording, run) {
            return match run.setup {
                SetupStatus::Failed => FrameState::Failed,
                SetupStatus::Passed => FrameState::Replayed,
                SetupStatus::Pending => FrameState::Pending,
            };
        }
        return if failure.is_some_and(|f| f.step == -1) { FrameState::Failed } else { FrameState::Idle };
    }
    let index = step as usize;
    if recording {
        let live = run.and_then(|r| r.steps.get(index)).copied();
        if let Some(live) = live.filter(|s| *s != StepStatus::Idle) {
            return from_status(live);
        }
    }
    let take = demo.media.takes.get(index).and_then(Option::as_ref);
    if failure.is_some_and(|f| f.step == step) && take.map(|t| t.status) != Some(TakeStatus::Fresh) {
        return FrameState::Failed;
    }
    let Some(take) = take else { return FrameState::Missing };
    if take.status == TakeStatus::Stale {
        return FrameState::Stale;
    }
    if take.drifted == Some(true) { FrameState::Drifted } else { FrameState::Fresh }
}

/// Whether an accepted Repair in the last run changed this Step (-1: Setup).
pub fn was_repaired(run: Option<&RecordRunView>, step: i32) -> bool {
    run.is_some_and(|r| r.repairs.iter().any(|x| x.accepted && x.step == step))
}

/// Steps without a fresh Take: what "Record" films by default.
pub fn unfilmed(demo: &DemoDetail) -> Vec<usize> {
    (0..demo.plan.steps.len())
        .filter(|&i| demo.media.takes.get(i).and_then(Option::as_ref).map(|t| t.status) != Some(TakeStatus::Fresh))
        .collect()
}

/// "Setup" or "Step 3", with ", Action 2" when an Action is given.
pub fn place_of(step: i32, action: Option<u32>) -> String {
    let place = if step < 0 { "Setup".to_owned() } else { format!("Step {}", step + 1) };
    match action {
        Some(a) => format!("{place}, Action {}", a + 1),
        None => place,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn demo(takes: Value, run: Value) -> DemoDetail {
        let mut value = json!({
            "id": "d1", "projectId": "p1", "title": "T", "state": "draft", "updatedAt": "2026-01-01T00:00:00.000Z",
            "steps": 3,
            "plan": {"version": 2, "title": "T", "startPath": "/", "steps": [
                {"narration": "a", "actions": []}, {"narration": "b", "actions": []}, {"narration": "c", "actions": []}]},
            "media": {"shots": [null, null, null], "takes": takes, "clips": [null, null, null]},
            "settings": {"voice": {"provider": "kokoro"}, "planner": null, "browser": {"source": "launch"}},
            "viewport": {"width": 1280, "height": 720},
            "startPointSet": true,
        });
        if !run.is_null() {
            value["run"] = run;
        }
        serde_json::from_value(value).expect("sample demo parses")
    }

    fn take(status: &str, drifted: bool) -> Value {
        let mut t = json!({"url": "/t.mp4", "length": 2.0, "recordedAt": "2026-01-01T00:00:00.000Z", "status": status});
        if drifted {
            t["drifted"] = json!(true);
        }
        t
    }

    fn run(extra: Value) -> Value {
        let mut base = json!({
            "targets": [0, 1, 2], "steps": ["filmed", "filming", "pending"], "setup": "passed",
            "fingerprintFixes": [], "repairs": [], "at": "2026-01-01T00:00:00.000Z",
        });
        for (k, v) in extra.as_object().expect("object") {
            base[k] = v.clone();
        }
        base
    }

    #[test]
    fn a_failure_stays_active_unless_the_run_passed() {
        let failure = json!({"step": 1, "action": 0, "error": "boom", "url": "/"});
        let d = demo(json!([null, null, null]), run(json!({"failure": failure})));
        assert_eq!(active_failure(d.run.as_ref()).map(|f| f.step), Some(1));
        let d = demo(json!([null, null, null]), run(json!({"failure": failure, "passed": true})));
        assert!(active_failure(d.run.as_ref()).is_none());
        assert!(active_failure(None).is_none());
    }

    #[test]
    fn saved_takes_name_the_frame_state() {
        let d = demo(json!([take("fresh", false), take("stale", false), take("fresh", true)]), Value::Null);
        assert_eq!(frame_state(&d, 0, false), FrameState::Fresh);
        assert_eq!(frame_state(&d, 1, false), FrameState::Stale);
        assert_eq!(frame_state(&d, 2, false), FrameState::Drifted);
        let d = demo(json!([null, null, null]), Value::Null);
        assert_eq!(frame_state(&d, 0, false), FrameState::Missing);
    }

    #[test]
    fn a_recording_run_overrides_the_take_except_when_idle() {
        let d = demo(json!([take("fresh", false), take("fresh", false), null]), run(json!({"steps": ["filmed", "idle", "pending"]})));
        assert_eq!(frame_state(&d, 0, true), FrameState::Filmed);
        assert_eq!(frame_state(&d, 1, true), FrameState::Fresh);
        assert_eq!(frame_state(&d, 2, true), FrameState::Pending);
        assert_eq!(frame_state(&d, 0, false), FrameState::Fresh);
    }

    #[test]
    fn a_failed_step_shows_failed_until_it_has_a_fresh_take() {
        let failure = json!({"step": 1, "action": 0, "error": "boom", "url": "/"});
        let d = demo(json!([null, take("stale", false), null]), run(json!({"failure": failure})));
        assert_eq!(frame_state(&d, 1, false), FrameState::Failed);
        let d = demo(json!([null, take("fresh", false), null]), run(json!({"failure": failure})));
        assert_eq!(frame_state(&d, 1, false), FrameState::Fresh);
    }

    #[test]
    fn setup_is_replayed_while_recording_and_failed_after_a_setup_failure() {
        let d = demo(json!([null, null, null]), run(json!({"setup": "pending"})));
        assert_eq!(frame_state(&d, -1, true), FrameState::Pending);
        let d = demo(json!([null, null, null]), run(json!({"setup": "passed"})));
        assert_eq!(frame_state(&d, -1, true), FrameState::Replayed);
        assert_eq!(frame_state(&d, -1, false), FrameState::Idle);
        let failure = json!({"step": -1, "action": 0, "error": "x", "url": "/"});
        let d = demo(json!([null, null, null]), run(json!({"setup": "failed", "failure": failure})));
        assert_eq!(frame_state(&d, -1, true), FrameState::Failed);
        assert_eq!(frame_state(&d, -1, false), FrameState::Failed);
    }

    #[test]
    fn unfilmed_lists_steps_without_a_fresh_take() {
        let d = demo(json!([take("fresh", false), take("stale", false), null]), Value::Null);
        assert_eq!(unfilmed(&d), [1, 2]);
    }

    #[test]
    fn repairs_count_only_when_accepted() {
        let before = json!([]);
        let r = demo(
            json!([null, null, null]),
            run(json!({"repairs": [
                {"step": 0, "before": before, "after": before, "accepted": false},
                {"step": 2, "before": before, "after": before, "accepted": true}]})),
        );
        assert!(!was_repaired(r.run.as_ref(), 0));
        assert!(was_repaired(r.run.as_ref(), 2));
        assert!(!was_repaired(None, 2));
    }

    #[test]
    fn labels_and_places_read_as_the_ts_ones() {
        assert_eq!(FrameState::Stale.label(), ("Changed", "fix"));
        assert_eq!(FrameState::Drifted.label(), ("Filmed", "ok"));
        assert_eq!(FrameState::NotReached.label(), ("Not reached", "idle"));
        assert_eq!(place_of(-1, None), "Setup");
        assert_eq!(place_of(0, Some(1)), "Step 1, Action 2");
    }
}
