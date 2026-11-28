//! `diff2demo setup`: downloads what is not in the binary (ADR 0011/0012) into the user directory. Idempotent:
//! finished pieces are skipped and an interrupted download restarts that piece. It asks once, with sizes.

use std::io::{BufRead, Write};

use d2d_types::config::{ProjectConfig, VoiceProviderId};
use d2d_types::{Error, Log, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Voice,
    Chromium,
    Ffmpeg,
    /// adb, for an Android `app` in the config.
    Adb,
}

impl Piece {
    pub fn parse(s: &str) -> Result<Piece> {
        match s {
            "voice" => Ok(Piece::Voice),
            "chromium" | "chrome" => Ok(Piece::Chromium),
            "ffmpeg" => Ok(Piece::Ffmpeg),
            "adb" | "android" | "platform-tools" => Ok(Piece::Adb),
            _ => Err(Error(format!("--only takes voice, chromium, ffmpeg or adb (not \"{s}\")"))),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Piece::Voice => "voice: ONNX Runtime (~30 MB), Kokoro model (~90 MB) and voice file",
            Piece::Chromium => "chromium: Chrome for Testing (~150 MB)",
            Piece::Ffmpeg => "ffmpeg: static build (~20 MB)",
            Piece::Adb => "adb: Android platform-tools (~15 MB)",
        }
    }
}

/// The pieces still missing for the configured Demo path. A provider that does not use a piece never fetches it.
pub fn missing(cfg: Option<&ProjectConfig>, only: Option<Piece>) -> Vec<Piece> {
    let voice = cfg.and_then(|c| c.voice.as_ref());
    let kokoro_voice = voice.and_then(|v| v.voice.clone()).unwrap_or_else(|| d2d_kokoro::DEFAULT_VOICE.to_string());
    let uses_kokoro = voice.is_none_or(|v| v.provider == VoiceProviderId::Kokoro);
    let attach_or_remote = cfg.and_then(|c| c.browser.as_ref()).is_some_and(|b| b.source != d2d_types::config::BrowserSource::Launch);
    let mut out = Vec::new();
    if uses_kokoro && !d2d_kokoro::is_installed(&kokoro_voice) {
        out.push(Piece::Voice);
    }
    if !attach_or_remote && d2d_cdp::find_chrome().is_err() {
        out.push(Piece::Chromium);
    }
    if d2d_media::FfmpegPath::resolve().is_err() {
        out.push(Piece::Ffmpeg);
    }
    let android = cfg.and_then(|c| c.app.as_ref()).is_some_and(|a| a.platform == d2d_types::device::Platform::Android);
    if (android || only == Some(Piece::Adb)) && d2d_android::adb::find_adb().is_err() {
        out.push(Piece::Adb);
    }
    match only {
        Some(p) => {
            // `--only` forces that piece even when something usable is already found.
            if out.contains(&p) { vec![p] } else { Vec::new() }
        }
        None => out,
    }
}

fn confirm(question: &str) -> bool {
    eprint!("{question} [Y/n] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return false;
    }
    !matches!(line.trim().to_lowercase().as_str(), "n" | "no")
}

/// Downloads the missing pieces. `yes`: no question (also when stdin is not a terminal and `yes` is set).
pub fn run(cfg: Option<&ProjectConfig>, only: Option<Piece>, yes: bool, log: &Log) -> Result<()> {
    let todo = missing(cfg, only);
    if todo.is_empty() {
        log("✓ Nothing to download: every piece this Demo needs is already in place.");
        return Ok(());
    }
    log("Will download:");
    for p in &todo {
        log(&format!("  • {}", p.label()));
    }
    if !yes && !confirm("Download now?") {
        return Err(Error::new("Setup cancelled. Run `diff2demo setup` when you are ready."));
    }
    install(&todo, cfg, log)
}

pub fn install(pieces: &[Piece], cfg: Option<&ProjectConfig>, log: &Log) -> Result<()> {
    let voice = cfg.and_then(|c| c.voice.as_ref()).and_then(|v| v.voice.clone()).unwrap_or_else(|| d2d_kokoro::DEFAULT_VOICE.to_string());
    for p in pieces {
        match p {
            Piece::Voice => {
                d2d_kokoro::ensure_installed(&voice, log)?;
                if d2d_types::util::which("espeak-ng").is_none() {
                    log("! espeak-ng is not installed: Kokoro needs it for phonemes (brew install espeak-ng, or apt install espeak-ng)");
                }
            }
            Piece::Chromium => {
                d2d_setup::chrome::install(log)?;
            }
            Piece::Ffmpeg => {
                d2d_setup::ffmpeg::install(log)?;
            }
            Piece::Adb => {
                d2d_setup::platform_tools::install(log)?;
            }
        }
    }
    log("✓ Setup done. Run `diff2demo doctor` to check everything.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_are_checked() {
        assert_eq!(Piece::parse("chromium").unwrap(), Piece::Chromium);
        assert!(Piece::parse("everything").is_err());
    }
}
