//! End-to-end `produce` against the demo Target App (`examples/demo-app`). The plan-only and cancel tests need no
//! browser; the filming tests skip with a printed note when Chrome, ffmpeg or `say` is missing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{Arc, Mutex};

use d2d_ai::author::{Failure as AuthorFailure, Repair, Repairer};
use d2d_cdp::browser::SessionOptions;
use d2d_media::{Clip, FfmpegPath, RecordReport, create_voice_with, narrate_clip};
use d2d_run::{ProduceError, ProduceOptions, ProduceResult, RecordOptions, produce, record_takes, start_target_app};
use d2d_types::config::{BrowserConfig, DEFAULT_OUT_WIDTH, ProjectConfig, Viewport, VoiceConfig, VoiceProviderId};
use d2d_types::plan::{Action, Plan, Step, validate_plan};
use d2d_types::user::load_keys;
use d2d_types::util::{Cancel, Log};
use d2d_types::{Error, Result};

// Each test that starts the demo app has its own port: `cargo test` runs tests in parallel.
const FILMING_PORT: u16 = 4610;
const BROKEN_PORT: u16 = 4611;
const REPAIR_PORT: u16 = 4612;

const PLAN: &str = r#"{"version":2,"title":"Tasks tour","startPath":"/tasks","steps":[
  {"narration":"Here is the task list.","actions":[{"action":"goto","path":"/tasks"}]},
  {"narration":"Now the board.","actions":[{"action":"goto","path":"/board"}]}
]}"#;

const BROKEN_PLAN: &str = r##"{"version":2,"title":"Broken","startPath":"/tasks","steps":[
  {"narration":"Press the missing button.","actions":[{"action":"click","selector":"#no-such-button"}]}
]}"##;

/// Step 1 clicks a button that does not exist; the Repairer points it at the Board link in the demo app's nav.
const REPAIR_PLAN: &str = r##"{"version":2,"title":"Repair","startPath":"/tasks","setup":[{"action":"goto","path":"/login"},{"action":"fill","selector":"input[name=\"email\"]","value":"reader@acme.test"},{"action":"fill","selector":"input[name=\"password\"]","value":"any"},{"action":"click","selector":"button[type=\"submit\"]"}],"steps":[
  {"narration":"Open the task list.","actions":[{"action":"goto","path":"/tasks"}]},
  {"narration":"Go to the board.","actions":[{"action":"click","selector":"#no-such-button"}]}
]}"##;

const BOARD_LINK: &str = r#"a[href="/board"]"#;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A fresh scratch directory for one test.
fn scratch(name: &str) -> Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("d2d-run-e2e-{}-{name}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// The demo app is started on `port` (its `PORT` variable) unless something already answers there.
fn config(port: u16, repair_attempts: Option<u32>) -> ProjectConfig {
    ProjectConfig {
        url: format!("http://127.0.0.1:{port}"),
        start: Some(format!("PORT={port} cargo run -q -p demo-app")),
        ui_paths: None,
        stages: None,
        viewport: Some(Viewport { width: 1280, height: 720 }),
        device: None,
        app: None,
        browser: Some(BrowserConfig::default()),
        auth_profile: None,
        voice: Some(VoiceConfig { provider: VoiceProviderId::Say, voice: None, model: None, speed: None }),
        planner: None,
        transcriber: None,
        repair_attempts,
        out_width: None,
    }
}

/// A log that keeps every line, so a test can check what the run reported.
fn capture() -> (Log, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = lines.clone();
    let log: Log = Arc::new(move |m: &str| {
        if let Ok(mut v) = sink.lock() {
            v.push(m.to_string());
        }
    });
    (log, lines)
}

fn options(dir: &Path, plan: &Path, port: u16, repair_attempts: Option<u32>, stop_after_plan: bool, log: Log) -> ProduceOptions {
    ProduceOptions {
        repo: repo_root(),
        config: config(port, repair_attempts),
        out: dir.join("demo.mp4"),
        plan_file: Some(plan.to_path_buf()),
        range: None,
        uncommitted: false,
        brief: None,
        hint: None,
        stop_after_plan,
        retake: Vec::new(),
        ledger: false,
        log,
        cancel: Cancel::new(),
    }
}

fn run(o: &ProduceOptions) -> Result<ProduceResult> {
    produce(o).map_err(|e: ProduceError| Error::new(e.to_string()))
}

/// Returns false (after printing why) when a tool the filming tests need is missing.
fn tools_present() -> bool {
    let missing = if FfmpegPath::resolve().is_err() {
        Some("ffmpeg")
    } else if d2d_cdp::find_chrome().is_err() {
        Some("Chrome")
    } else if !Path::new("/usr/bin/say").exists() {
        Some("say")
    } else {
        None
    };
    if let Some(tool) = missing {
        eprintln!("skipped: {tool} not found (set DIFF2DEMO_FFMPEG / DIFF2DEMO_CHROME or install it)");
        return false;
    }
    true
}

fn plan_of(json: &str) -> Result<Plan> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| Error::new(e.to_string()))?;
    validate_plan(&value, false)
}

/// Stands in for the planner: points the broken click at the Board link.
struct FixSelector;

impl Repairer for FixSelector {
    fn repair(&self, plan: &Plan, f: &AuthorFailure) -> Result<Repair> {
        let step = usize::try_from(f.step).ok().and_then(|i| plan.steps.get(i)).ok_or_else(|| Error::new("no such Step"))?;
        let click = Action::Click {
            selector: BOARD_LINK.into(),
            fingerprint: None,
            at: None,
            wait_for: None,
            modifiers: None,
            double: None,
        };
        Ok(Repair::Step(Step { narration: step.narration.clone(), actions: vec![click] }))
    }
}

/// Films REPAIR_PLAN against a running demo app at `url`, with the Say voice and the FixSelector Repairer.
fn film_repaired(dir: &Path, url: &str, log: &Log) -> Result<(Plan, RecordReport)> {
    let ffmpeg = FfmpegPath::resolve()?;
    let voice_cfg = VoiceConfig { provider: VoiceProviderId::Say, voice: None, model: None, speed: None };
    let voice = create_voice_with(&voice_cfg, &load_keys(), Some(ffmpeg.clone()));
    let narration_dir = dir.join("narration");
    let narrate = |i: usize, step: &Step| -> Result<Clip> {
        narrate_clip(voice.as_ref(), &voice_cfg, &step.narration, &narration_dir.join(format!("step-{i}")), None)
    };
    let session = || SessionOptions { viewport: Viewport { width: 1280, height: 720 }, ..Default::default() };
    let browser = BrowserConfig::default();
    let cancel = Cancel::new();
    let mut plan = plan_of(REPAIR_PLAN)?;
    let takes = dir.join("takes");
    let report = record_takes(
        &mut plan,
        &RecordOptions {
            browser: &browser,
            session: &session,
            ffmpeg: &ffmpeg,
            base_url: url,
            out_width: DEFAULT_OUT_WIDTH,
            log,
            dir: &takes,
            steps: &[0, 1],
            narrate: &narrate,
            repairer: Some(&FixSelector as &dyn Repairer),
            attempts: 1,
            cancel: &cancel,
            on_progress: None,
            on_take: None,
            decide: None,
            on_repair: None,
            open_app: None,
        },
    )?;
    Ok((plan, report))
}

#[test]
fn plan_file_stops_after_saving_when_asked() -> Result<()> {
    let dir = scratch("plan-only")?;
    let plan = dir.join("tasks.plan.json");
    fs::write(&plan, PLAN)?;
    let (log, lines) = capture();
    let r = run(&options(&dir, &plan, FILMING_PORT, None, true, log))?;
    assert!(r.passed);
    assert!(r.outputs.is_empty());
    assert!(r.report_file.is_none());
    assert!(!dir.join("demo.takes").exists(), "a plan-only run films nothing");
    let lines = lines.lock().map_err(|_| Error::new("log poisoned"))?;
    assert!(lines.iter().any(|l| l.contains("Tasks tour") && l.contains("2 Steps")), "{lines:?}");
    Ok(())
}

#[test]
fn films_joins_and_reuses_takes() -> Result<()> {
    if !tools_present() {
        return Ok(());
    }
    let dir = scratch("films")?;
    let plan = dir.join("tasks.plan.json");
    fs::write(&plan, PLAN)?;

    let (log, _) = capture();
    let first = run(&options(&dir, &plan, FILMING_PORT, Some(0), false, log))?;
    assert!(first.passed);
    let report = first.report_file.as_ref().ok_or_else(|| Error::new("a filming run writes a report"))?;
    assert!(report.exists());
    assert!(dir.join("demo.mp4").exists(), "the Demo is written beside --out");
    for out in &first.outputs {
        assert!(out.exists(), "missing output {}", out.display());
    }

    // Every Take is fresh now, so the second run only joins them.
    let (log, lines) = capture();
    let second = run(&options(&dir, &plan, FILMING_PORT, Some(0), false, log))?;
    assert!(second.passed);
    assert!(second.report_file.is_none(), "nothing was filmed");
    let lines = lines.lock().map_err(|_| Error::new("log poisoned"))?;
    assert!(lines.iter().any(|l| l.contains("Every Step already has a Take")), "{lines:?}");
    drop(lines);

    // A Retake films Step 0 again even though its Take is fresh.
    let (log, _) = capture();
    let mut again = options(&dir, &plan, FILMING_PORT, Some(0), false, log);
    again.retake = vec![0];
    let third = run(&again)?;
    assert!(third.passed);
    assert!(third.report_file.is_some(), "a Retake films the Step again");
    Ok(())
}

#[test]
fn missing_selector_without_repair_is_a_recording_failure() -> Result<()> {
    if !tools_present() {
        return Ok(());
    }
    let dir = scratch("broken")?;
    let plan = dir.join("broken.plan.json");
    fs::write(&plan, BROKEN_PLAN)?;
    let (log, _) = capture();
    match produce(&options(&dir, &plan, BROKEN_PORT, Some(0), false, log)) {
        Err(ProduceError::RecordingFailed(msg)) => {
            assert!(msg.contains("no Demo was written"), "{msg}");
            assert!(!dir.join("demo.mp4").exists());
            Ok(())
        }
        Err(e) => Err(Error::new(format!("expected a recording failure, got: {e}"))),
        Ok(r) => Err(Error::new(format!("expected a recording failure, got a Demo: {r:?}"))),
    }
}

#[test]
fn a_repairer_fixes_a_broken_step_and_the_run_films_it() -> Result<()> {
    if !tools_present() {
        return Ok(());
    }
    let dir = scratch("repair")?;
    let cfg = config(REPAIR_PORT, None);
    let (log, lines) = capture();
    let mut app = start_target_app(&cfg.url, cfg.start.as_deref(), &repo_root(), &log, 90)?;
    let outcome = film_repaired(&dir, &cfg.url, &log);
    app.stop();
    let (plan, report) = outcome?;
    assert!(report.passed, "the repaired plan films: {:?} {:?} {:?}", report.failure, report.repair_error, lines.lock().ok().map(|l| l.clone()));
    assert_eq!(report.repairs.len(), 1, "one Repair was applied");
    assert!(report.repairs[0].accepted, "the Repair was accepted");
    assert_eq!(report.filmed, vec![0, 1]);
    assert!(
        matches!(&plan.steps[1].actions[..], [Action::Click { selector, .. }] if selector == BOARD_LINK),
        "the Step carries the Repair: {:?}",
        plan.steps[1].actions
    );
    Ok(())
}

#[test]
fn a_cancelled_run_films_nothing() -> Result<()> {
    let Ok(ffmpeg) = FfmpegPath::resolve() else {
        eprintln!("skipped: ffmpeg not found (set DIFF2DEMO_FFMPEG)");
        return Ok(());
    };
    let dir = scratch("cancel")?;
    let (log, _) = capture();
    let browser = BrowserConfig::default();
    let session = || SessionOptions::default();
    let narrate = |_: usize, _: &Step| -> Result<Clip> { Err(Error::new("no Narration: the run was cancelled first")) };
    let cancel = Cancel::new();
    cancel.cancel();
    let mut plan = plan_of(REPAIR_PLAN)?;
    let takes = dir.join("takes");
    let outcome = record_takes(
        &mut plan,
        &RecordOptions {
            browser: &browser,
            session: &session,
            ffmpeg: &ffmpeg,
            base_url: "http://127.0.0.1:1",
            out_width: DEFAULT_OUT_WIDTH,
            log: &log,
            dir: &takes,
            steps: &[0],
            narrate: &narrate,
            repairer: None,
            attempts: 0,
            cancel: &cancel,
            on_progress: None,
            on_take: None,
            decide: None,
            on_repair: None,
            open_app: None,
        },
    );
    match outcome {
        Err(e) => {
            assert!(e.to_string().contains("Cancelled"), "{e}");
            assert!(!takes.join("takes.json").exists(), "a cancelled run stores no Take");
            Ok(())
        }
        Ok(r) => Err(Error::new(format!("a cancelled run must fail, but it reported passed={}", r.passed))),
    }
}
