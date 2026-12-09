//! diff2demo: Change → narrated Demo. See docs/ROADMAP.md and GLOSSARY.md.

mod args;
mod doctor;
mod engine;
mod planner_setup;
mod setup;
mod teach;

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use d2d_types::config::{CONFIG_FILE, ProjectConfig, VoiceConfig, VoiceProviderId, config_path, load_config, write_config};
use d2d_types::util::{display_path, stderr_log};
use d2d_types::{Error, Result};

fn main() -> ExitCode {
    let code = match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("✗ {e}");
            1
        }
    };
    // The Kokoro session must be released before exit (see d2d-kokoro docs).
    d2d_kokoro::shutdown();
    ExitCode::from(code)
}

fn run() -> Result<u8> {
    let parsed = args::parse(std::env::args().skip(1).collect())?;
    let f = &parsed.flags;
    let repo = std::path::absolute(f.repo.as_deref().unwrap_or("."))?;
    let (command, rest) = match parsed.positionals.split_first() {
        Some((c, r)) => (c.as_str(), r),
        None => ("render", &[][..]),
    };
    if f.version {
        println!("diff2demo {}", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }
    if f.help {
        print!("{}", args::HELP);
        return Ok(0);
    }
    match command {
        "init" => init(&repo, f).map(|()| 0),
        "doctor" => doctor(&repo, f),
        "setup" => setup_cmd(&repo, f).map(|()| 0),
        "studio" => studio(rest, &repo, f).map(|()| 0),
        "voices" => voices(rest).map(|()| 0),
        "stats" => stats(f).map(|()| 0),
        "planner" => planner_setup::run(&repo, f).map(|()| 0),
        "render" | "plan" => render(command == "plan", &repo, f),
        "teach" => teach::teach(&repo, f),
        "import" => teach::import(rest, &repo, f).map(|()| 0),
        "rewrite" => teach::rewrite(rest, &repo, f).map(|()| 0),
        "auth" if rest.first().map(String::as_str) == Some("login") && rest.len() > 1 => auth_login(&rest[1], &repo, f).map(|()| 0),
        _ => {
            eprint!("{}", args::HELP);
            Ok(2)
        }
    }
}

fn ask(question: &str, default: &str) -> String {
    eprint!("  {question} [{default}]: ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    let t = line.trim();
    if t.is_empty() { default.to_string() } else { t.to_string() }
}

fn init(repo: &Path, f: &args::Flags) -> Result<()> {
    if config_path(repo).exists() && !f.force {
        return Err(Error(format!("{CONFIG_FILE} already exists (use --force to replace it)")));
    }
    let d = d2d_ai::detect::detect_project(repo)?;
    println!("Detected from {}:", d.basis);
    let mut cfg = d.config;
    cfg.voice = Some(VoiceConfig { provider: VoiceProviderId::Kokoro, voice: Some(d2d_kokoro::DEFAULT_VOICE.into()), model: None, speed: Some(1.0) });
    if f.yes {
        println!("  url {}\n  start {}\n  uiPaths {}", cfg.url, cfg.start.as_deref().unwrap_or("(none)"),
            cfg.ui_paths.as_ref().filter(|p| !p.is_empty()).map(|p| p.join(", ")).unwrap_or_else(|| "(whole Change)".into()));
    } else {
        cfg.url = ask("Target App URL", &cfg.url);
        let start = ask("Start command (- for none)", cfg.start.as_deref().unwrap_or("-"));
        cfg.start = (start != "-").then_some(start);
        let ui = ask("UI paths, comma-separated globs (- for the whole Change)", &cfg.ui_paths.as_ref().filter(|p| !p.is_empty()).map(|p| p.join(", ")).unwrap_or_else(|| "-".into()));
        cfg.ui_paths = Some(ui.split(',').map(str::trim).filter(|s| !s.is_empty() && *s != "-").map(String::from).collect());
        let voice = ask("Voice (kokoro, say, openai, elevenlabs)", "kokoro");
        if voice != "kokoro" {
            let provider = match voice.as_str() {
                "say" => VoiceProviderId::Say,
                "openai" => VoiceProviderId::Openai,
                "elevenlabs" => VoiceProviderId::Elevenlabs,
                v => return Err(Error(format!("Unknown voice \"{v}\""))),
            };
            cfg.voice = Some(VoiceConfig { provider, voice: None, model: None, speed: None });
        }
    }
    println!("✓ {}  (commit it; keys and Auth Profiles stay in your user directory)", display_path(&write_config(repo, &cfg)?));
    Ok(())
}

pub(crate) fn load(repo: &Path) -> Result<Option<ProjectConfig>> {
    load_config(repo)
}

fn doctor(repo: &Path, f: &args::Flags) -> Result<u8> {
    let file = load(repo)?;
    let cfg = if file.is_some() || f.url.is_some() { Some(args::settings(f, file, repo)?) } else { None };
    let keys = d2d_types::user::load_keys();
    let port = f.port.as_deref().and_then(|p| p.parse().ok()).unwrap_or(4545);
    let ctx = doctor::Context { repo, config: cfg.as_ref(), keys: &keys, online: f.online, port };
    if f.fix {
        setup::run(cfg.as_ref(), None, true, &stderr_log())?;
    }
    let (planner, host) = doctor::planner(&ctx);
    let mut checks = vec![
        doctor::platform(),
        doctor::userdir(),
        doctor::git(&ctx),
        doctor::curl(),
        doctor::config(&ctx),
        doctor::ffmpeg(),
        doctor::chrome(&ctx),
        doctor::attach(&ctx),
        doctor::voice(&ctx),
        doctor::talk(&ctx),
        planner,
        doctor::port(&ctx),
        doctor::secrets(&ctx),
    ];
    checks.extend(doctor::android(&ctx));
    if f.online {
        checks.extend(doctor::network(&ctx, host.as_deref()));
    }
    if f.json {
        print!("{}", doctor::render_json(&checks));
    } else {
        print!("{}", doctor::render_text(&checks));
    }
    Ok(doctor::exit_code(&checks) as u8)
}

fn setup_cmd(repo: &Path, f: &args::Flags) -> Result<()> {
    let file = load(repo)?;
    let cfg = if file.is_some() || f.url.is_some() { Some(args::settings(f, file, repo)?) } else { None };
    let only = f.only.as_deref().map(setup::Piece::parse).transpose()?;
    setup::run(cfg.as_ref(), only, f.yes, &stderr_log())
}

pub(crate) fn println_log() -> d2d_types::Log {
    std::sync::Arc::new(|l| println!("{l}"))
}

pub(crate) fn render(plan_only: bool, repo: &Path, f: &args::Flags) -> Result<u8> {
    let retake = f.retake.as_deref().map(args::parse_retake).transpose()?.unwrap_or_default();
    let sources: Vec<&str> = [
        f.plan.is_some().then_some("--plan"),
        f.range.is_some().then_some("--range"),
        f.uncommitted.then_some("--uncommitted"),
        f.brief.is_some().then_some("--brief"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if sources.len() > 1 {
        return Err(Error(format!("Use one of {}: each says what to plan from", sources.join(", "))));
    }
    if f.brief.as_deref().is_some_and(|b| b.trim().is_empty()) {
        return Err(Error::new("--brief needs what the Demo should show"));
    }
    let config = args::settings(f, load(repo)?, repo)?;
    let log = println_log();
    let r = d2d_run::produce::produce(&d2d_run::produce::ProduceOptions {
        repo: repo.to_path_buf(),
        config,
        out: std::path::absolute(f.out.as_deref().unwrap_or("demo.mp4"))?,
        plan_file: f.plan.as_ref().map(PathBuf::from),
        range: f.range.clone(),
        uncommitted: f.uncommitted,
        brief: f.brief.as_ref().map(|b| b.trim().to_string()),
        hint: f.hint.clone(),
        stop_after_plan: plan_only,
        retake,
        ledger: true,
        log: log.clone(),
        cancel: d2d_types::Cancel::new(),
    });
    let r = match r {
        Ok(r) => r,
        Err(d2d_run::produce::ProduceError::RecordingFailed(m)) => {
            eprintln!("✗ {m}");
            return Ok(3);
        }
        Err(d2d_run::produce::ProduceError::Other(e)) => return Err(e),
    };
    println!("✓ Plan     {}", display_path(&r.plan_file));
    if let Some(rf) = &r.report_file {
        println!("✓ Report   {}", display_path(rf));
    }
    for o in &r.outputs {
        let name = o.to_string_lossy();
        let label = if name.ends_with(".mp4") { "Demo    " } else if name.ends_with(".srt") { "Captions" } else if name.ends_with(".gif") { "Preview " } else { "Guide   " };
        println!("✓ {label} {}", display_path(o));
    }
    Ok(0)
}

fn auth_login(name: &str, repo: &Path, f: &args::Flags) -> Result<()> {
    let url = match &f.url {
        Some(u) => u.clone(),
        None => load(repo)?.map(|c| c.url).ok_or_else(|| Error::new("auth login needs --url (or a config with \"url\")"))?,
    };
    let win = d2d_cdp::auth::open_login(name, &url)?;
    println!("Sign in to {url} in the browser window, then press Enter here (or close the window).");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        let _ = tx.send(());
    });
    while rx.try_recv().is_err() && !win.is_closed() {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let file = win.save()?;
    println!("✓ Auth Profile \"{name}\" saved to {}", file.display());
    Ok(())
}

static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

unsafe extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
}

extern "C" fn on_signal(_: i32) {
    // An atomic store is async-signal-safe; the main thread does the real shutdown.
    STOP.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn studio(paths: &[String], repo: &Path, f: &args::Flags) -> Result<()> {
    let here: Vec<String> = if config_path(repo).exists() || repo.join(".git").exists() { vec![repo.display().to_string()] } else { vec![] };
    let port = match f.port.as_deref() {
        None => 4545,
        Some(p) => p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| Error(format!("--port must be a port number, not \"{p}\"")))?,
    };
    let log = println_log();
    let handle = d2d_studio::start_studio(d2d_studio::StudioOptions {
        port,
        repos: if paths.is_empty() { here } else { paths.to_vec() },
        log: log.clone(),
        engine: std::sync::Arc::new(engine::RealEngine),
    })?;
    println!("✓ Studio at {}  (Ctrl-C to stop)", handle.url);
    if !f.no_open {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        if std::process::Command::new(opener).arg(&handle.url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().is_err() {
            println!("  (could not run {opener}; open the URL yourself)");
        }
    }
    // SIGINT = 2, SIGTERM = 15.
    unsafe {
        signal(2, on_signal as extern "C" fn(i32) as usize);
        signal(15, on_signal as extern "C" fn(i32) as usize);
    }
    while !STOP.load(std::sync::atomic::Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    println!("Stopping the Studio …");
    handle.close();
    Ok(())
}

/// `stats` reads the run ledger (`<userDir>/ledger.jsonl`) and prints the north star and its parts. Local only.
fn stats(f: &args::Flags) -> Result<()> {
    let file = d2d_types::ledger::ledger_path();
    let s = d2d_types::ledger::summarize(&d2d_types::ledger::read_from(&file)?);
    if f.json {
        println!("{}", serde_json::to_string_pretty(&s).map_err(|e| Error(e.to_string()))?);
    } else {
        print!("{}", d2d_types::ledger::render_text(&s, &file));
    }
    Ok(())
}

/// `voices` lists the Kokoro voices and which are downloaded; `voices get <name…|all>` downloads more. A voice
/// file is about 0.5 MB; the runtime and model they run on come from `setup --only voice`.
fn voices(rest: &[String]) -> Result<()> {
    let log = stderr_log();
    match rest.first().map(String::as_str) {
        None | Some("list") => {
            for v in d2d_kokoro::VOICES {
                let mark = if d2d_kokoro::voice_installed(v) { "✓" } else { " " };
                let default = if *v == d2d_kokoro::DEFAULT_VOICE { "  (default)" } else { "" };
                println!("{mark} {v}{default}");
            }
            println!("\n✓ = downloaded. Get more: diff2demo voices get <voice…|all>. Use one: voice.voice in the config, or --voice kokoro:<voice>.");
            Ok(())
        }
        Some("get") => {
            let names: Vec<&str> = match &rest[1..] {
                [] => return Err(Error::new("voices get needs voice names (see `diff2demo voices`) or `all`")),
                [a] if a == "all" => d2d_kokoro::VOICES.to_vec(),
                list => list.iter().map(String::as_str).collect(),
            };
            if let Some(bad) = names.iter().find(|n| !d2d_kokoro::VOICES.contains(n)) {
                return Err(Error(format!("\"{bad}\" is not a Kokoro voice (see `diff2demo voices`)")));
            }
            for n in &names {
                d2d_kokoro::ensure_voice(n, &log)?;
            }
            println!("✓ {} voice{} ready", names.len(), if names.len() == 1 { "" } else { "s" });
            if !d2d_kokoro::runtime_installed() || !d2d_kokoro::model_installed() {
                println!("  The Kokoro runtime and model are not downloaded yet: diff2demo setup --only voice");
            }
            Ok(())
        }
        Some(other) => Err(Error(format!("Unknown voices command \"{other}\" (list, get)"))),
    }
}
