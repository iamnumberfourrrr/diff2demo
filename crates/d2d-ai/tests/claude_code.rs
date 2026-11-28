//! The Claude Code planner, driven by a fake `claude` script on PATH. Kept to one test function because
//! it mutates the process PATH; separate test functions could run in parallel and see each other's PATH.

use std::fs;
use std::path::{Path, PathBuf};

use d2d_ai::planner::{PlannerRequest, create_planner};
use d2d_types::config::{PlannerConfig, PlannerProviderId};
use d2d_types::user::Keys;
use d2d_types::util::{Cancel, null_log};

fn write_fake_claude(dir: &Path, stdout_json: &str, exit: i32) {
    fs::create_dir_all(dir).expect("fake bin dir");
    let script = dir.join("claude");
    // `printf` is a shell builtin: the test sets PATH to the fake bin dir alone, so `cat` would not resolve.
    fs::write(&script, format!("#!/bin/sh\nprintf '%s\\n' '{stdout_json}'\nexit {exit}\n")).expect("write fake claude");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod fake claude");
    }
}

fn run_once(cwd: &PathBuf) -> d2d_types::Result<String> {
    let cfg = PlannerConfig { provider: PlannerProviderId::ClaudeCode, model: None, base_url: None };
    let keys = Keys { anthropic: None, openai: None, openrouter: None, elevenlabs: None };
    let planner = create_planner(&cfg, &keys)?;
    let log = null_log();
    let cancel = Cancel::default();
    planner.run(&PlannerRequest { system: "sys", prompt: "plan", cwd, log: &log, cancel: &cancel })
}

#[test]
fn claude_cli_result_is_read_back_failures_surface_and_a_missing_cli_is_explained() {
    let base = std::env::temp_dir().join(format!("d2d-ai-claude-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let cwd = base.join("repo");
    fs::create_dir_all(&cwd).expect("repo dir");
    let bin = base.join("bin");
    let original_path = std::env::var_os("PATH").unwrap_or_default();

    // 1. A successful run returns the CLI's `result`, trimmed.
    write_fake_claude(&bin, r#"{"result":"  {\"ok\":1}  ","is_error":false}"#, 0);
    // SAFETY: this is the only test in this binary that touches PATH, and it runs single-threaded here.
    unsafe { std::env::set_var("PATH", &bin) };
    assert_eq!(run_once(&cwd).expect("success run"), r#"{"ok":1}"#);

    // 2. The CLI may exit 0 and still flag `is_error`; that counts as a failure with its message.
    write_fake_claude(&bin, r#"{"result":"quota exhausted","is_error":true}"#, 0);
    let err = run_once(&cwd).expect_err("is_error must fail");
    assert!(err.0.contains("quota exhausted"), "error: {}", err.0);

    // 3. No `claude` on PATH: the install hint, not a raw spawn error.
    let empty = base.join("empty");
    fs::create_dir_all(&empty).expect("empty dir");
    unsafe { std::env::set_var("PATH", &empty) };
    let missing = run_once(&cwd).expect_err("no CLI");
    assert_eq!(
        missing.0,
        "`claude` CLI not found on PATH. Install Claude Code, or choose another planner provider."
    );

    unsafe { std::env::set_var("PATH", original_path) };
    let _ = fs::remove_dir_all(&base);
}
