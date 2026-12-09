//! `diff2demo doctor`: one line per prerequisite of the *configured* Demo path, each non-ok line with the exact
//! fix. A check that the configuration does not use is `skip`. A failing check never stops the others, and none
//! of them depends on the pieces they check being healthy (a broken voice runtime must still produce a report).

use std::path::Path;
use std::process::Command;

use d2d_types::config::{BrowserSource, ProjectConfig, VoiceProviderId};
use d2d_types::user::{Keys, user_dir};
use d2d_types::util::{display_path, which};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warn,
    Fail,
    Skip,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Warn => "warn",
            Status::Fail => "fail",
            Status::Skip => "skip",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Check {
    pub id: &'static str,
    pub status: Status,
    pub message: String,
    /// The command or setting that fixes a non-ok check.
    pub fix: Option<String>,
}

impl Check {
    pub fn ok(id: &'static str, message: impl Into<String>) -> Self {
        Check { id, status: Status::Ok, message: message.into(), fix: None }
    }
    pub fn skip(id: &'static str, message: impl Into<String>) -> Self {
        Check { id, status: Status::Skip, message: message.into(), fix: None }
    }
    pub fn warn(id: &'static str, message: impl Into<String>, fix: impl Into<String>) -> Self {
        Check { id, status: Status::Warn, message: message.into(), fix: Some(fix.into()) }
    }
    pub fn fail(id: &'static str, message: impl Into<String>, fix: impl Into<String>) -> Self {
        Check { id, status: Status::Fail, message: message.into(), fix: Some(fix.into()) }
    }
}

/// What the checks look at: the repo's config (or the defaults), the keys, and the flags that change them.
pub struct Context<'a> {
    pub repo: &'a Path,
    /// `None`: no config file, check the defaults.
    pub config: Option<&'a ProjectConfig>,
    pub keys: &'a Keys,
    pub online: bool,
    pub port: u16,
}

impl Context<'_> {
    pub fn voice(&self) -> VoiceProviderId {
        self.config.and_then(|c| c.voice.as_ref()).map_or(VoiceProviderId::Kokoro, |v| v.provider)
    }
    pub fn browser(&self) -> BrowserSource {
        self.config.and_then(|c| c.browser.as_ref()).map_or(BrowserSource::Launch, |b| b.source)
    }
}

pub fn exit_code(checks: &[Check]) -> i32 {
    i32::from(checks.iter().any(|c| c.status == Status::Fail))
}

pub fn render_text(checks: &[Check]) -> String {
    let mut out = String::new();
    for c in checks {
        let mark = match c.status {
            Status::Ok => "✓",
            Status::Warn => "!",
            Status::Fail => "✗",
            Status::Skip => "-",
        };
        out.push_str(&format!("{mark} {:<14} {}\n", c.id, c.message));
        if let (Some(fix), true) = (&c.fix, c.status != Status::Ok) {
            out.push_str(&format!("                 fix: {fix}\n"));
        }
    }
    let (fails, warns) = (
        checks.iter().filter(|c| c.status == Status::Fail).count(),
        checks.iter().filter(|c| c.status == Status::Warn).count(),
    );
    out.push_str(&match (fails, warns) {
        (0, 0) => "\nEverything this Demo needs is in place.\n".to_string(),
        (0, w) => format!("\nReady, with {w} warning{}.\n", if w == 1 { "" } else { "s" }),
        (f, _) => format!("\n{f} problem{} to fix before filming.\n", if f == 1 { "" } else { "s" }),
    });
    out
}

/// A stable shape for CI and bug reports.
pub fn render_json(checks: &[Check]) -> String {
    let list: Vec<_> = checks
        .iter()
        .map(|c| serde_json::json!({ "id": c.id, "status": c.status.word(), "message": c.message, "fix": c.fix }))
        .collect();
    let v = serde_json::json!({ "ok": exit_code(checks) == 0, "checks": list });
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

fn run_version(tool: &str, arg: &str) -> Option<String> {
    let out = Command::new(tool).arg(arg).output().ok()?;
    let text = String::from_utf8_lossy(if out.stdout.is_empty() { &out.stderr } else { &out.stdout }).into_owned();
    text.lines().next().map(str::to_string)
}

pub fn platform() -> Check {
    match d2d_setup::platform() {
        Ok((os, arch)) => Check::ok("platform", format!("{os:?} {arch:?}")),
        Err(e) => Check::fail("platform", e.0, "use macOS or Linux (Windows through WSL)"),
    }
}

pub fn userdir() -> Check {
    let dir = user_dir();
    let probe = dir.join(".doctor-write-test");
    let writable = std::fs::write(&probe, b"x").is_ok();
    let _ = std::fs::remove_file(&probe);
    if !writable {
        return Check::fail("userdir", format!("{} is not writable", display_path(&dir)), "set DIFF2DEMO_HOME to a writable folder");
    }
    match free_bytes(&dir) {
        Some(b) if b < 500 << 20 => Check::fail("userdir", format!("{} free in {}", human(b), display_path(&dir)), "free some disk space or set DIFF2DEMO_HOME"),
        Some(b) if b < 2 << 30 => Check::warn("userdir", format!("{} free in {}", human(b), display_path(&dir)), "models and Takes need about 2 GB"),
        Some(b) => Check::ok("userdir", format!("{} ({} free)", display_path(&dir), human(b))),
        None => Check::ok("userdir", display_path(&dir)),
    }
}

fn human(b: u64) -> String {
    if b >= 1 << 30 { format!("{:.1} GB", b as f64 / (1u64 << 30) as f64) } else { format!("{} MB", b >> 20) }
}

/// Free bytes where `dir` lives, from `df -k` (no libc dependency).
fn free_bytes(dir: &Path) -> Option<u64> {
    let out = Command::new("df").arg("-k").arg(dir).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().nth(1)?;
    line.split_whitespace().nth(3)?.parse::<u64>().ok().map(|k| k * 1024)
}

pub fn git(ctx: &Context) -> Check {
    match run_version("git", "--version") {
        None => Check::fail("git", "git is not on PATH", "install git (Planning from a Change reads the repository with it)"),
        Some(v) => {
            let is_repo = Command::new("git").arg("-C").arg(ctx.repo).args(["rev-parse", "--is-inside-work-tree"]).output().is_ok_and(|o| o.status.success());
            if is_repo { Check::ok("git", format!("{v}; {} is a repository", display_path(ctx.repo))) } else { Check::ok("git", format!("{v} ({} is not a repository: plan from a Brief)", display_path(ctx.repo))) }
        }
    }
}

pub fn curl() -> Check {
    match run_version("curl", "--version") {
        Some(v) => Check::ok("curl", v.split(" (").next().unwrap_or(&v).to_string()),
        None => Check::fail("curl", "curl is not on PATH", "install curl (planner and voice APIs and downloads use it)"),
    }
}

pub fn config(ctx: &Context) -> Check {
    match ctx.config {
        Some(c) => Check::ok("config", format!("{} (url {})", d2d_types::config::CONFIG_FILE, c.url)),
        None => Check::warn("config", format!("no {} in {}: the defaults apply", d2d_types::config::CONFIG_FILE, display_path(ctx.repo)), "diff2demo init"),
    }
}

pub fn ffmpeg() -> Check {
    let ff = match d2d_media::FfmpegPath::resolve() {
        Ok(f) => f,
        Err(e) => return Check::fail("ffmpeg", e.0, "diff2demo setup --only ffmpeg"),
    };
    match ff.encoders() {
        Ok(enc) if enc.libx264 && enc.aac => Check::ok("ffmpeg", format!("{} (libx264, aac)", display_path(ff.path()))),
        Ok(enc) => Check::fail(
            "ffmpeg",
            format!("{} lacks {}", display_path(ff.path()), [(!enc.libx264).then_some("libx264"), (!enc.aac).then_some("aac")].into_iter().flatten().collect::<Vec<_>>().join(" and ")),
            "diff2demo setup --only ffmpeg (a full build), or point DIFF2DEMO_FFMPEG at one",
        ),
        Err(e) => Check::fail("ffmpeg", format!("{} does not run: {}", display_path(ff.path()), e.0), "diff2demo setup --only ffmpeg"),
    }
}

/// A Talk-through needs someone to write the words down. Checked only when the config sets a `transcriber`, or an
/// OpenAI key is there to be the default one: without either, nobody has asked for a Talk-through.
pub fn talk(ctx: &Context) -> Check {
    let cfg = ctx.config.and_then(|c| c.transcriber.as_ref());
    match d2d_media::listen::transcriber_ready(cfg, ctx.keys) {
        Ok(()) => {
            let who = cfg.and_then(|c| c.base_url.clone()).filter(|u| !u.is_empty()).unwrap_or_else(|| "OpenAI".into());
            let mic = std::env::var("DIFF2DEMO_MIC").ok().filter(|m| !m.is_empty()).unwrap_or_else(|| "the default microphone".into());
            Check::ok("talk-through", format!("transcribed by {who}; listens to {mic}"))
        }
        Err(_) if cfg.is_none() => Check::skip("talk-through", "no transcriber set (only teach --talk needs one)"),
        Err(e) => Check::fail("talk-through", e.0, "set OPENAI_API_KEY, or \"transcriber\": { \"baseUrl\": … } in the config"),
    }
}

pub fn voice(ctx: &Context) -> Check {
    match ctx.voice() {
        VoiceProviderId::Kokoro => {
            let voice = ctx.config.and_then(|c| c.voice.as_ref()).and_then(|v| v.voice.clone()).unwrap_or_else(|| d2d_kokoro::DEFAULT_VOICE.to_string());
            if !d2d_kokoro::VOICES.contains(&voice.as_str()) {
                return Check::fail("voice", format!("\"{voice}\" is not a Kokoro voice"), "diff2demo voices (lists them), then set voice.voice in the config");
            }
            let mut missing = Vec::new();
            if which("espeak-ng").is_none() {
                missing.push("espeak-ng (brew install espeak-ng, or apt install espeak-ng)");
            }
            let engine_missing = !d2d_kokoro::runtime_installed() || !d2d_kokoro::model_installed();
            if engine_missing {
                missing.push("the Kokoro runtime and model");
            }
            let voice_missing = !d2d_kokoro::voice_installed(&voice);
            if voice_missing {
                missing.push("the voice file");
            }
            if missing.is_empty() {
                Check::ok("voice", format!("kokoro, voice {voice}: runtime, model and espeak-ng found"))
            } else {
                let fix = if engine_missing { "diff2demo setup --only voice".to_string() } else if voice_missing { format!("diff2demo voices get {voice}") } else { "install espeak-ng".to_string() };
                Check::fail("voice", format!("kokoro voice {voice} is missing {}", missing.join(" and ")), fix)
            }
        }
        VoiceProviderId::Say => {
            if which("say").is_some() { Check::ok("voice", "say (macOS)") } else { Check::fail("voice", "`say` exists on macOS only", "use --voice kokoro") }
        }
        VoiceProviderId::Openai => key("voice", "OpenAI", &ctx.keys.openai, "OPENAI_API_KEY"),
        VoiceProviderId::Elevenlabs => key("voice", "ElevenLabs", &ctx.keys.elevenlabs, "ELEVENLABS_API_KEY"),
    }
}

fn key(id: &'static str, who: &str, k: &Option<String>, var: &str) -> Check {
    match k {
        Some(_) => Check::ok(id, format!("{who} key found")),
        None => Check::fail(id, format!("no {who} key"), format!("set {var} in the environment or a .env file")),
    }
}

pub fn chrome(ctx: &Context) -> Check {
    if ctx.browser() != BrowserSource::Launch {
        return Check::skip("chrome", "browser source is not launch");
    }
    if ctx.config.is_some_and(|c| c.url.is_empty() && c.app.as_ref().is_some_and(|a| a.platform.is_native())) {
        return Check::skip("chrome", "the config films an app, not a web page");
    }
    match d2d_cdp::find_chrome() {
        Ok(p) => Check::ok("chrome", display_path(&p)),
        Err(e) => Check::fail("chrome", e.0, "diff2demo setup --only chromium"),
    }
}

/// Android apps (ADR 0013): adb, and a device or emulator to film on. Skipped unless the config names an app.
pub fn android(ctx: &Context) -> Vec<Check> {
    use d2d_types::device::Platform;
    let Some(app) = ctx.config.and_then(|c| c.app.as_ref()) else {
        return vec![Check::skip("android", "no app in the config")];
    };
    match app.platform {
        Platform::Android => {}
        Platform::Ios => return vec![Check::fail("ios", "iOS apps cannot be filmed yet", "film the Android build, or the web app")],
        Platform::Web => return vec![Check::skip("android", "app.platform is web")],
    }
    let bin = match d2d_android::adb::find_adb() {
        Ok(b) => b,
        Err(e) => return vec![Check::fail("adb", e.0, "diff2demo setup --only adb")],
    };
    let mut out = vec![Check::ok("adb", display_path(&bin))];
    if app.id.trim().is_empty() {
        out.push(Check::fail("app", "app.id is empty", "set app.id to the package name, e.g. com.example.app"));
    }
    out.push(match d2d_android::adb::devices(&bin) {
        Ok(d) if d.len() == 1 => Check::ok("android-device", d[0].clone()),
        Ok(d) if d.is_empty() && app.emulator.is_some() => {
            Check::ok("android-device", format!("none running; emulator {} is booted when filming", app.emulator.as_deref().unwrap_or_default()))
        }
        Ok(d) if d.is_empty() => Check::fail(
            "android-device",
            "no device or emulator is running",
            "start an emulator in Android Studio, connect a phone with USB debugging on, or set app.emulator to an AVD name",
        ),
        Ok(d) if app.serial.as_ref().is_some_and(|s| d.contains(s)) => Check::ok("android-device", app.serial.clone().unwrap_or_default()),
        Ok(d) => Check::fail("android-device", format!("several devices: {}", d.join(", ")), "set app.serial to one of them"),
        Err(e) => Check::fail("android-device", e.0, "restart adb: adb kill-server && adb start-server"),
    });
    out
}

/// The planner this Demo would use, resolved exactly as `render` does. Returns the check and the host to probe
/// with `--online`.
pub fn planner(ctx: &Context) -> (Check, Option<String>) {
    use d2d_types::config::PlannerProviderId as P;
    let cfg = match ctx.config.and_then(|c| c.planner.clone()) {
        Some(c) => Ok(c),
        None => d2d_ai::planner::default_planner_config(ctx.keys),
    };
    let cfg = match cfg {
        Ok(c) => c,
        Err(e) => return (Check::fail("planner", e.0.lines().next().unwrap_or("no planner").to_string(), "diff2demo planner (guided), or set OPENROUTER_API_KEY, ANTHROPIC_API_KEY or OPENAI_API_KEY in the environment or a .env file, or install Claude Code (`claude`)"), None),
    };
    let host = match (cfg.provider, cfg.base_url.as_deref()) {
        (_, Some(u)) => Some(u.to_string()),
        (P::Openrouter, _) => Some("https://openrouter.ai".to_string()),
        (P::Anthropic, _) => Some("https://api.anthropic.com".to_string()),
        (P::Openai, _) => Some("https://api.openai.com".to_string()),
        (P::ClaudeCode, _) => None,
    };
    match d2d_ai::planner::create_planner(&cfg, ctx.keys) {
        Ok(p) => (Check::ok("planner", format!("{:?}", p.id()).to_lowercase()), host),
        Err(e) => (Check::fail("planner", e.0, "diff2demo planner (guided), or set the key named above in the environment or a .env file"), None),
    }
}

pub fn attach(ctx: &Context) -> Check {
    match ctx.browser() {
        BrowserSource::Attach => {
            let endpoint = ctx.config.and_then(|c| c.browser.as_ref()).and_then(|b| b.endpoint.clone()).unwrap_or_default();
            if endpoint.is_empty() || endpoint == "auto" {
                Check::warn("browser-attach", "attach uses your everyday Chrome (Chrome 144 or later)", "open chrome://inspect/#remote-debugging and turn remote debugging on; Chrome asks you to Allow each connection")
            } else {
                Check::ok("browser-attach", format!("endpoint {endpoint}"))
            }
        }
        BrowserSource::Remote => Check::ok("browser-remote", "remote CDP endpoint (reachability is checked when filming)"),
        BrowserSource::Launch => Check::skip("browser-attach", "browser source is launch"),
    }
}

pub fn port(ctx: &Context) -> Check {
    match std::net::TcpListener::bind(("127.0.0.1", ctx.port)) {
        Ok(_) => Check::ok("port", format!("{} is free for the Studio", ctx.port)),
        Err(_) => Check::warn("port", format!("{} is in use", ctx.port), "diff2demo studio --port <other>"),
    }
}

/// A `.env` found upward from the working directory must be git-ignored where it sits in a repository.
pub fn secrets(ctx: &Context) -> Check {
    let mut at = Some(ctx.repo);
    while let Some(d) = at {
        let env = d.join(".env");
        if env.is_file() {
            let tracked = Command::new("git").arg("-C").arg(d).args(["ls-files", "--error-unmatch", ".env"]).output().is_ok_and(|o| o.status.success());
            let ignored = Command::new("git").arg("-C").arg(d).args(["check-ignore", "-q", ".env"]).status().is_ok_and(|s| s.success());
            let in_repo = Command::new("git").arg("-C").arg(d).args(["rev-parse", "--git-dir"]).output().is_ok_and(|o| o.status.success());
            return if tracked {
                Check::warn("secrets", format!("{} is tracked by git", display_path(&env)), "git rm --cached .env, then add .env to .gitignore")
            } else if in_repo && !ignored {
                Check::warn("secrets", format!("{} is not git-ignored", display_path(&env)), "add .env to .gitignore")
            } else {
                Check::ok("secrets", format!("{} is not committed", display_path(&env)))
            };
        }
        at = d.parent();
    }
    Check::skip("secrets", "no .env file")
}

/// `--online`: the hosts the configured pieces download from or call.
pub fn network(ctx: &Context, planner_host: Option<&str>) -> Vec<Check> {
    let mut hosts: Vec<(&str, String)> = Vec::new();
    if let Some(h) = planner_host {
        hosts.push(("planner", h.to_string()));
    }
    if ctx.voice() == VoiceProviderId::Kokoro && !d2d_kokoro::is_installed(d2d_kokoro::DEFAULT_VOICE) {
        hosts.push(("voice download", "https://huggingface.co".into()));
        hosts.push(("voice runtime", "https://files.pythonhosted.org".into()));
    }
    if d2d_setup::chrome::find_installed().is_none() {
        hosts.push(("chrome download", "https://storage.googleapis.com".into()));
    }
    if hosts.is_empty() {
        return vec![Check::skip("network", "nothing to download or call")];
    }
    hosts
        .into_iter()
        .map(|(what, url)| {
            let r = d2d_types::http::request(&d2d_types::http::Request { method: "HEAD".into(), url: url.clone(), timeout_secs: 10, ..Default::default() });
            match r {
                Ok(_) => Check::ok("network", format!("{what}: {url} reachable")),
                Err(e) => Check::fail("network", format!("{what}: {url} unreachable ({})", e.0), "check your proxy settings, or copy the pieces into the user directory"),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_code_follows_fail_only() {
        let ok = vec![Check::ok("a", "x"), Check::warn("b", "y", "z"), Check::skip("c", "n")];
        assert_eq!(exit_code(&ok), 0);
        let bad = vec![Check::ok("a", "x"), Check::fail("b", "y", "z")];
        assert_eq!(exit_code(&bad), 1);
    }

    #[test]
    fn text_names_the_fix_and_json_is_stable() {
        let checks = vec![Check::fail("ffmpeg", "missing", "diff2demo setup --only ffmpeg"), Check::ok("git", "2.50")];
        let t = render_text(&checks);
        assert!(t.contains("✗ ffmpeg") && t.contains("fix: diff2demo setup --only ffmpeg") && t.contains("1 problem to fix"));
        let j: serde_json::Value = serde_json::from_str(&render_json(&checks)).unwrap();
        assert_eq!(j["ok"], false);
        assert_eq!(j["checks"][0]["id"], "ffmpeg");
        assert_eq!(j["checks"][1]["fix"], serde_json::Value::Null);
    }
}
