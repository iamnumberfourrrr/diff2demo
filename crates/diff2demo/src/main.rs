//! diff2demo: Change → narrated Demo. See docs/ROADMAP.md and GLOSSARY.md.

mod args;
mod doctor;
mod setup;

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
    let (command, _rest) = match parsed.positionals.split_first() {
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

fn load(repo: &Path) -> Result<Option<ProjectConfig>> {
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
        planner,
        doctor::port(&ctx),
        doctor::secrets(&ctx),
    ];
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

#[allow(dead_code)]
fn _unused(_: PathBuf) {}
