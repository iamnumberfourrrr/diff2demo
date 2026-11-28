//! Filming an Android Plan end to end against a fake device: the recording loop, Takes, Fingerprint fixes and the
//! ffmpeg overlay run for real; only adb is replaced. Skips when ffmpeg is missing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use d2d_android::{AndroidDriver, DriverOptions, Shell};
use d2d_cdp::browser::SessionOptions;
use d2d_media::{Clip, FfmpegPath};
use d2d_run::{RecordOptions, load_takes, record_takes};
use d2d_types::config::BrowserConfig;
use d2d_types::device::{AppConfig, Platform};
use d2d_types::plan::{Plan, Step, validate_plan};
use d2d_types::util::{Cancel, Log};
use d2d_types::{Error, Result};

const SHOP: &str = include_str!("../../d2d-android/tests/fixtures/shop.xml");

/// A phone that always shows the shop screen; `pull` hands back a short test video.
struct Phone {
    video: PathBuf,
    log: Arc<Mutex<Vec<String>>>,
}

impl Shell for Phone {
    fn adb(&self, args: &[&str]) -> Result<Vec<u8>> {
        let line = args.join(" ");
        self.log.lock().map_err(|_| Error::new("poisoned"))?.push(line.clone());
        match args {
            ["exec-out", "uiautomator", ..] => Ok(SHOP.as_bytes().to_vec()),
            ["exec-out", "screencap", ..] => Ok(b"\x89PNG\r\n\x1a\nfake".to_vec()),
            ["shell", "wm size"] => Ok(b"Physical size: 1080x2400\n".to_vec()),
            ["pull", _, dest] => {
                fs::copy(&self.video, dest)?;
                Ok(vec![])
            }
            _ => Ok(vec![]),
        }
    }
}

fn scratch(name: &str) -> Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("d2d-run-android-{}-{name}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn test_video(ffmpeg: &FfmpegPath, dir: &Path) -> Result<PathBuf> {
    let out = dir.join("device.mp4");
    let ok = Command::new(ffmpeg.path())
        .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=540x1200:rate=30:duration=4"])
        .args(["-pix_fmt", "yuv420p"])
        .arg(&out)
        .status()?
        .success();
    if !ok {
        return Err(Error::new("could not make the test video"));
    }
    Ok(out)
}

fn plan(json: &str) -> Result<Plan> {
    validate_plan(&serde_json::from_str(json)?, false)
}

fn film(name: &str, plan_json: &str) -> Result<Option<(Plan, d2d_media::RecordReport, Vec<String>, PathBuf)>> {
    let Ok(ffmpeg) = FfmpegPath::resolve() else {
        eprintln!("skipped: no ffmpeg");
        return Ok(None);
    };
    let dir = scratch(name)?;
    let video = test_video(&ffmpeg, &dir)?;
    let commands = Arc::new(Mutex::new(Vec::new()));
    let cancel = Cancel::new();
    let app = AppConfig { platform: Platform::Android, id: "com.example.shop".into(), ..AppConfig::default() };
    let open = || -> Result<AndroidDriver> {
        let mut o = DriverOptions::new(app.clone());
        o.cancel = cancel.clone();
        o.timeout = Duration::from_millis(300);
        o.poll = Duration::from_millis(10);
        AndroidDriver::new(Box::new(Phone { video: video.clone(), log: commands.clone() }), o)
    };
    let narrate = |_: usize, _: &Step| -> Result<Clip> { Ok(Clip { file: dir.join("none.wav"), duration: 0.5 }) };
    let session = SessionOptions::default;
    let browser = BrowserConfig::default();
    let log: Log = Arc::new(|_: &str| {});
    let mut plan = plan(plan_json)?;
    let takes = dir.join("takes");
    let steps: Vec<usize> = (0..plan.steps.len()).collect();
    let report = record_takes(
        &mut plan,
        &RecordOptions {
            browser: &browser,
            session: &session,
            ffmpeg: &ffmpeg,
            base_url: "",
            out_width: 360,
            log: &log,
            dir: &takes,
            steps: &steps,
            narrate: &narrate,
            repairer: None,
            attempts: 0,
            cancel: &cancel,
            on_progress: None,
            on_take: None,
            decide: None,
            on_repair: None,
            open_app: Some(&open),
        },
    )?;
    let commands = commands.lock().map_err(|_| Error::new("poisoned"))?.clone();
    Ok(Some((plan, report, commands, takes)))
}

#[test]
fn an_android_plan_is_filmed_into_takes() -> Result<()> {
    let json = r#"{"version": 2, "title": "Pay", "startPath": "", "platform": "android", "steps": [
        {"narration": "Type your email.", "actions": [{"action": "fill", "selector": "id=email", "value": "ana@x.dev"}]},
        {"narration": "Then pay.", "actions": [{"action": "click", "selector": "text=\"Pay now\""}]}
    ]}"#;
    let Some((plan, report, commands, takes)) = film("filmed", json)? else { return Ok(()) };
    assert!(report.passed, "{report:?}");
    assert_eq!(report.filmed, vec![0, 1]);
    // Launched from scratch, then the field typed into and the button tapped, each filmed by screenrecord.
    assert!(commands.iter().any(|c| c == "shell am force-stop com.example.shop"), "{commands:?}");
    assert!(commands.iter().any(|c| c == "shell input text ana@x.dev"), "{commands:?}");
    assert!(commands.iter().any(|c| c == "shell input tap 540 2175"), "{commands:?}");
    assert_eq!(commands.iter().filter(|c| c.starts_with("pull /sdcard/Download/d2d-step-")).count(), 2);
    let set = load_takes(&takes)?;
    assert_eq!(set.takes.len(), 2);
    for t in &set.takes {
        assert!(takes.join(&t.file).exists(), "{t:?}");
        assert!(t.length > 1.0 && t.end > t.start, "{t:?}");
    }
    // Fingerprints were captured from the hierarchy.
    let fp = match &plan.steps[1].actions[0] {
        d2d_types::plan::Action::Click { fingerprint, .. } => fingerprint.clone(),
        _ => None,
    };
    assert_eq!(fp.and_then(|f| f.test_id).as_deref(), Some("pay"));
    Ok(())
}

#[test]
fn a_renamed_view_is_found_by_its_fingerprint_and_filmed_again() -> Result<()> {
    let json = r#"{"version": 2, "title": "Pay", "startPath": "", "platform": "android", "steps": [
        {"narration": "Pay.", "actions": [{"action": "click", "selector": "id=old_pay",
          "fingerprint": {"role": "button", "name": "Pay now", "text": "Pay now", "testId": "old_pay", "tag": "Button",
                          "box": {"x": 42, "y": 2100, "width": 996, "height": 150}}}]}
    ]}"#;
    let Some((plan, report, _, _)) = film("fingerprint", json)? else { return Ok(()) };
    assert!(report.passed, "{report:?}");
    assert_eq!(report.fingerprint_fixes.len(), 1, "{report:?}");
    assert_eq!(plan.steps[0].actions[0].selector(), Some("role=button[name=\"Pay now\"s]"));
    Ok(())
}

#[test]
fn hover_on_android_is_refused_before_filming() {
    let json = r#"{"version": 2, "title": "x", "startPath": "", "platform": "android", "steps": [
        {"narration": "n", "actions": [{"action": "hover", "selector": "id=pay"}]}]}"#;
    assert!(plan(json).is_err());
}

#[test]
fn the_android_example_plan_is_valid() -> Result<()> {
    let p = plan(include_str!("../../../examples/android-shop.plan.json"))?;
    assert_eq!(p.platform(), Platform::Android);
    Ok(())
}
