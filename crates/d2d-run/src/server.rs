//! Starts the Target App with the configured command and waits for its URL (`server.ts`).
//!
//! The start command runs through `sh -c` in its own process group: a dev server spawns children that outlive a
//! killed shell, so stopping signals the whole group.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use d2d_types::http::{Request, request};
use d2d_types::util::Log;
use d2d_types::{Result, err};

/// A Target App this run may have started. `stop` is a no-op when the App was already running.
pub struct TargetApp {
    pub started: bool,
    child: Option<Child>,
}

impl TargetApp {
    /// Signals the App's whole process group. Safe to call more than once.
    pub fn stop(&mut self) {
        let Some(child) = self.child.as_mut() else { return };
        // The group id is the shell's pid (`process_group(0)` at spawn). Signal the group so children die too;
        // fall back to the shell alone if the group signal fails (the group may already have exited).
        #[cfg(unix)]
        {
            unsafe extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            const SIGTERM: i32 = 15;
            let Ok(pid) = i32::try_from(child.id()) else { return };
            // SAFETY: plain libc `kill` with a pid we spawned; a stale pid can at worst signal a reused group, which
            // the fallback below covers when the call fails.
            if unsafe { kill(-pid, SIGTERM) } == 0 {
                return;
            }
        }
        let _ = child.kill();
    }
}

/// Whether `url` answers now. Any HTTP status below 500 counts: a 4xx is the App answering (the browser shows it).
fn responds(url: &str) -> bool {
    match request(&Request { method: "GET".into(), url: url.into(), timeout_secs: 2, ..Default::default() }) {
        Ok(r) => r.status < 500,
        Err(_) => false,
    }
}

/// A URL served from this machine, which only a start command (or the author) can bring up.
/// Hand-rolled rather than parsing with a URL crate: the check only needs the host of an `http(s)://` URL.
pub fn is_local(url: &str) -> bool {
    let host = url_host(url).unwrap_or("");
    host == "localhost"
        || host.ends_with(".localhost")
        || host == "[::1]"
        || host.starts_with("127.")
        || host == "0.0.0.0"
}

/// The hostname as `new URL(url).hostname` would give it: no userinfo or port; IPv6 keeps its brackets.
/// `None` when the string has no `scheme://` (`URL.canParse` would be false).
fn url_host(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    let valid_scheme = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid_scheme {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if hostport.starts_with('[') {
        // `[::1]:4610` → `[::1]`.
        return hostport.find(']').map(|end| &hostport[..=end]);
    }
    Some(hostport.split_once(':').map_or(hostport, |(h, _)| h))
}

/// Reuses an App already answering at `url`; otherwise runs `start` in `cwd` and waits up to `timeout_s` seconds.
///
/// With no `start` there is nothing to wait for: a live website may be slow or answer a bot check with an error
/// status that a real browser passes, so the browser opens it anyway and reports what it actually gets.
pub fn start_target_app(
    url: &str,
    start: Option<&str>,
    cwd: &Path,
    log: &Log,
    timeout_s: u64,
) -> Result<TargetApp> {
    if responds(url) {
        log(&format!("• Target App already running at {url}"));
        return Ok(TargetApp { started: false, child: None });
    }
    let Some(start) = start.filter(|s| !s.is_empty()) else {
        if is_local(url) {
            return Err(err!(
                "Nothing answers at {url} and no start command is configured (\"start\" in the config, or --start)"
            ));
        }
        log(&format!("• {url} did not answer quickly and there is no start command; opening it in the browser anyway"));
        return Ok(TargetApp { started: false, child: None });
    };
    log(&format!("• Starting the Target App: {start}"));
    let mut command = Command::new("sh");
    command.arg("-c").arg(start).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|e| err!("Could not run \"{start}\": {e}"))?;
    let mut app = TargetApp { started: true, child: None };
    let deadline = Instant::now() + Duration::from_secs(timeout_s);
    loop {
        if let Some(status) = child.try_wait()? {
            // The group may still hold children the shell left behind; they are not ours to wait for.
            return Err(err!("\"{start}\" exited with code {} before {url} answered", status.code().unwrap_or(-1)));
        }
        if responds(url) {
            app.child = Some(child);
            return Ok(app);
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    app.child = Some(child);
    app.stop();
    Err(err!("The Target App did not answer at {url} within {timeout_s}s"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_urls_are_the_ones_only_this_machine_serves() {
        for url in [
            "http://localhost:3000/",
            "http://app.localhost/x",
            "http://127.0.0.1:4610",
            "http://127.1.2.3/",
            "http://0.0.0.0:8080",
            "http://[::1]:5173/",
            "https://user:pw@localhost:1/",
        ] {
            assert!(is_local(url), "{url} is local");
        }
        for url in ["https://example.com/", "http://localhost.example.com/", "http://1270.0.0.1/", "localhost:3000", "http://[2001:db8::1]/"] {
            assert!(!is_local(url), "{url} is not local");
        }
    }

    #[test]
    fn hosts_match_what_the_url_parser_gives() {
        assert_eq!(url_host("http://example.com:8080/a?b#c"), Some("example.com"));
        assert_eq!(url_host("http://[::1]:4610/"), Some("[::1]"));
        assert_eq!(url_host("http://a@b@host/"), Some("host"));
        assert_eq!(url_host("no-scheme/path"), None);
    }
}
