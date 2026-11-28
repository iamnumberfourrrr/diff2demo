//! The screencast that films an Action: cut time is left out of the MP4. Skips with a note when Chrome or ffmpeg
//! (`DIFF2DEMO_FFMPEG`) is missing.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use d2d_cdp::actor::Cutter;
use d2d_cdp::browser::{SessionOptions, open_session};
use d2d_cdp::capture::Screencast;
use d2d_types::config::{BrowserConfig, BrowserSource, Viewport};

/// A page that repaints every frame, so the screencast always has something new to send.
const ANIMATED: &str = r#"<!doctype html><html><body style="margin:0">
<div id="c" style="font:40px monospace">0</div>
<script>
function frame() { document.getElementById('c').textContent = Date.now() % 100000; requestAnimationFrame(frame); }
frame();
</script></body></html>"#;

const W: u32 = 320;
const H: u32 = 240;

/// Parses `Duration: HH:MM:SS.ff` from `ffmpeg -i`, which prints it on stderr and then fails (no output given).
fn probe_duration(ffmpeg: &Path, file: &Path) -> Option<f64> {
    let out = Command::new(ffmpeg).args(["-hide_banner", "-i"]).arg(file).output().ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    let line = text.lines().find(|l| l.trim_start().starts_with("Duration:"))?;
    let stamp = line.trim_start().trim_start_matches("Duration:").split(',').next()?.trim();
    let mut parts = stamp.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("d2d-cdp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn cut_time_is_left_out_of_the_video() {
    let _serial = common::serial();
    let Some(chrome) = common::chrome() else {
        eprintln!("skipped: no Chrome found (set DIFF2DEMO_CHROME)");
        return;
    };
    let Some(ffmpeg) = common::ffmpeg() else {
        eprintln!("skipped: no ffmpeg found (set DIFF2DEMO_FFMPEG)");
        return;
    };
    let port = common::serve(vec![("/", "text/html", ANIMATED.to_string())]);
    let cfg = BrowserConfig { source: BrowserSource::Launch, endpoint: None, headed: None };
    let opts = SessionOptions { viewport: Viewport { width: W, height: H }, chrome: Some(chrome), ..Default::default() };
    let s = open_session(&cfg, opts).expect("launch Chrome");
    s.page.goto(&format!("http://127.0.0.1:{port}/")).expect("goto");

    let dir = scratch("cut");
    let sc = Screencast::start(&s.page, &dir.join("frames")).expect("start screencast");
    thread::sleep(Duration::from_secs(1));
    let before_cut = sc.now();
    sc.cut();
    thread::sleep(Duration::from_millis(1500));
    sc.resume();
    thread::sleep(Duration::from_secs(1));
    let after_resume = sc.now();

    // The clock the Actor reads skips the paused stretch: 1.5 s of cut must not show up as elapsed video time.
    let paused_out = after_resume - before_cut;
    assert!(paused_out < 1.5, "cut time leaked into the clock: {paused_out:.2}s since the cut started");

    let out = dir.join("out.mp4");
    sc.stop(&out, &ffmpeg, W, H, None).expect("stop and encode");
    assert!(out.is_file(), "no video written");

    let duration = probe_duration(&ffmpeg, &out).expect("probe duration");
    // About 2 s of footage (1 s + 1 s around the cut), not the 3.5 s of wall time.
    assert!((1.4..=2.9).contains(&duration), "duration {duration:.2}s; expected about 2s with the cut removed");

    let _ = std::fs::remove_dir_all(&dir);
    s.close();
}

#[test]
fn without_a_cut_the_video_runs_for_the_whole_capture() {
    let _serial = common::serial();
    let Some(chrome) = common::chrome() else {
        eprintln!("skipped: no Chrome found (set DIFF2DEMO_CHROME)");
        return;
    };
    let Some(ffmpeg) = common::ffmpeg() else {
        eprintln!("skipped: no ffmpeg found (set DIFF2DEMO_FFMPEG)");
        return;
    };
    let port = common::serve(vec![("/", "text/html", ANIMATED.to_string())]);
    let cfg = BrowserConfig { source: BrowserSource::Launch, endpoint: None, headed: None };
    let opts = SessionOptions { viewport: Viewport { width: W, height: H }, chrome: Some(chrome), ..Default::default() };
    let s = open_session(&cfg, opts).expect("launch Chrome");
    s.page.goto(&format!("http://127.0.0.1:{port}/")).expect("goto");

    let dir = scratch("plain");
    let sc = Screencast::start(&s.page, &dir.join("frames")).expect("start screencast");
    thread::sleep(Duration::from_secs(2));
    let out = dir.join("out.mp4");
    sc.stop(&out, &ffmpeg, W, H, Some(160)).expect("stop and encode");

    let duration = probe_duration(&ffmpeg, &out).expect("probe duration");
    assert!((1.5..=2.8).contains(&duration), "duration {duration:.2}s; expected about 2s");

    let _ = std::fs::remove_dir_all(&dir);
    s.close();
}
