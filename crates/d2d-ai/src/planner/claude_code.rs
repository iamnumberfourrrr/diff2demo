//! Delegates to the local Claude Code CLI (`claude -p`), which runs its own
//! read-only tool loop over the repository. We only pass the system prompt,
//! the user prompt, and the tool allow-list, then read back the JSON result.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use d2d_types::config::{PlannerConfig, PlannerProviderId};
use d2d_types::{Error, Result};
use serde_json::Value;

use super::{Planner, PlannerRequest, non_empty};

/// A run that takes longer than this is asked to stop with SIGTERM. The CLI
/// can take minutes on a big repository, so this is a guard against a hang,
/// not a normal budget.
const TIMEOUT: Duration = Duration::from_secs(600);
const POLL: Duration = Duration::from_millis(100);
/// Substrings (lowercase) that mark a failure as an authentication problem.
/// Matched against the lowercased message, so the TS regex's `/i` flag and
/// `log ?in` both become explicit entries.
const AUTH_HINTS: [&str; 8] = [
    "authenticat",
    "login",
    "log in",
    "oauth",
    "401",
    "expired",
    "credential",
    "api key",
];

pub(crate) struct ClaudeCode {
    model: Option<String>,
}

pub(crate) fn create(cfg: &PlannerConfig) -> Box<dyn Planner> {
    Box::new(ClaudeCode {
        model: non_empty(&cfg.model).map(str::to_string),
    })
}

impl Planner for ClaudeCode {
    fn id(&self) -> PlannerProviderId {
        PlannerProviderId::ClaudeCode
    }

    fn run(&self, req: &PlannerRequest<'_>) -> Result<String> {
        run_claude(req, self.model.as_deref())
    }
}

fn run_claude(req: &PlannerRequest<'_>, model: Option<&str>) -> Result<String> {
    let mut args = vec![
        "-p",
        "--output-format",
        "json",
        "--allowedTools",
        "Read,Grep,Glob",
        "--permission-mode",
        "default",
    ];
    if let Some(m) = model {
        args.extend(["--model", m]);
    }
    args.extend(["--append-system-prompt", req.system]);

    let mut child = Command::new("claude")
        .args(&args)
        .current_dir(req.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(spawn_error)?;

    // The prompt is written on its own thread and any write error is ignored:
    // an early-exiting CLI reports through its exit status, and the write must
    // not block us from reading its output.
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = req.prompt.to_string();
        thread::spawn(move || {
            let _ = stdin.write_all(prompt.as_bytes());
        });
    }
    let out_reader = child.stdout.take().map(drain);
    let err_reader = child.stderr.take().map(drain);

    let status = wait_with_cancel(&mut child, req)?;
    let out = collect(out_reader);
    let err = collect(err_reader);
    finish(status, &out, &err)
}

/// Polls the child so cancellation takes effect within one poll interval. A
/// timeout sends SIGTERM once and keeps waiting, matching the TS behaviour.
fn wait_with_cancel(child: &mut Child, req: &PlannerRequest<'_>) -> Result<ExitStatus> {
    let started = Instant::now();
    let mut terminated = false;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(e) => return Err(Error(format!("failed to run claude: {e}"))),
        }
        if let Err(e) = req.cancel.check() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        if !terminated && started.elapsed() >= TIMEOUT {
            // `Child::kill` would send SIGKILL; the TS build sends SIGTERM so the
            // CLI can clean up, so we shell out to `kill -TERM`.
            let _ = Command::new("kill")
                .arg("-TERM")
                .arg(child.id().to_string())
                .status();
            terminated = true;
        }
        thread::sleep(POLL);
    }
}

/// Maps the CLI's exit into the planner's result. The CLI may exit 0 and still
/// report `is_error`, so that flag counts as a failure too. A failed run's
/// message is the CLI's `result`, or stderr, or stdout, in that order.
fn finish(status: ExitStatus, out: &str, err: &str) -> Result<String> {
    let parsed: Option<Value> = serde_json::from_str(out).ok();
    let result: Option<&str> = parsed
        .as_ref()
        .and_then(|v| v.get("result"))
        .and_then(Value::as_str);
    let is_error = parsed
        .as_ref()
        .and_then(|v| v.get("is_error"))
        .and_then(Value::as_bool)
        == Some(true);
    let failed = status.code() != Some(0) || is_error;
    if !failed {
        return Ok(result.unwrap_or(out).trim().to_string());
    }
    let label = exit_label(&status);
    let raw = match result {
        Some(r) => r,
        None if !err.is_empty() => err,
        None => out,
    };
    let mut msg = raw.trim().to_string();
    if msg.is_empty() {
        msg = format!("exit {label}");
    }
    if is_auth_failure(&msg) {
        msg.push_str("\n  → run `claude` once and /login, or set ANTHROPIC_API_KEY");
    }
    Err(Error(format!("claude exited {label}: {msg}")))
}

fn is_auth_failure(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    AUTH_HINTS.iter().any(|h| lower.contains(h))
}

fn exit_label(status: &ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => code.to_string(),
        (None, Some(sig)) => signal_name(sig),
        (None, None) => "unknown".to_string(),
    }
}

/// Names the common signals the way Node does. Other numbers are printed
/// as-is, which is a small deviation from the TS build.
fn signal_name(sig: i32) -> String {
    let name = match sig {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        6 => "SIGABRT",
        9 => "SIGKILL",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        _ => return sig.to_string(),
    };
    name.to_string()
}

/// A missing binary gets a message that points at the fix. Other spawn errors
/// (e.g. a missing working directory) keep the OS text.
fn spawn_error(e: std::io::Error) -> Error {
    if e.kind() == ErrorKind::NotFound {
        Error(
            "`claude` CLI not found on PATH. Install Claude Code, or choose another planner provider."
                .to_string(),
        )
    } else {
        Error(format!("failed to run claude: {e}"))
    }
}

/// Reads a pipe to EOF on its own thread so a full pipe cannot block the child.
fn drain<R: Read + Send + 'static>(mut reader: R) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = reader.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    })
}

fn collect(reader: Option<JoinHandle<String>>) -> String {
    reader.and_then(|h| h.join().ok()).unwrap_or_default()
}
