use std::path::Path;
use std::process::{Command, Stdio};

use d2d_types::config::{VoiceConfig, VoiceProviderId};
use d2d_types::{Result, err};

use super::{Clip, VoiceProvider, probe_duration, with_ext};
use crate::ffmpeg::FfmpegPath;

/// macOS `say`: no key, no download, robotic but instant.
pub struct SayVoice {
    voice: String,
    speed: f64,
    ffmpeg: Option<FfmpegPath>,
}

impl SayVoice {
    pub fn new(cfg: &VoiceConfig, ffmpeg: Option<FfmpegPath>) -> Self {
        SayVoice { voice: cfg.voice.clone().unwrap_or_else(|| "Samantha".into()), speed: cfg.speed.unwrap_or(1.0), ffmpeg }
    }
}

impl VoiceProvider for SayVoice {
    fn id(&self) -> VoiceProviderId {
        VoiceProviderId::Say
    }

    fn synthesize(&self, text: &str, base: &Path) -> Result<Clip> {
        if !cfg!(target_os = "macos") {
            return Err(err!(
                "The \"say\" voice only works on macOS (this is {}). Use provider \"kokoro\" (local), \"openai\" or \"elevenlabs\".",
                std::env::consts::OS
            ));
        }
        let file = with_ext(base, "aiff");
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let rate = (185.0 * self.speed).round() as i64;
        // `--` so a Narration that starts with a dash is text, not an option.
        let out = Command::new("say")
            .args(["-v", &self.voice, "-r", &rate.to_string(), "-o"])
            .arg(&file)
            .args(["--", text])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| err!("Could not run `say`: {e}"))?;
        if !out.status.success() {
            return Err(err!("`say` failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        let duration = probe_duration(self.ffmpeg.as_ref(), &file)?;
        Ok(Clip { file, duration })
    }
}
