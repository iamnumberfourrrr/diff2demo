use std::path::{Path, PathBuf};

use d2d_types::config::{VoiceConfig, VoiceProviderId};
use d2d_types::user::Keys;
use d2d_types::Result;
use serde_json::json;

use super::{Clip, VoiceProvider, post_to_file, probe_duration, require_key, with_ext};
use crate::ffmpeg::FfmpegPath;

/// OpenAI `/v1/audio/speech`, asked for WAV so ffmpeg reads the length exactly.
pub struct OpenAiVoice {
    cfg: VoiceConfig,
    key: Option<String>,
    base_url: String,
    ffmpeg: Option<FfmpegPath>,
}

impl OpenAiVoice {
    pub fn new(cfg: &VoiceConfig, keys: &Keys, ffmpeg: Option<FfmpegPath>) -> Self {
        OpenAiVoice { cfg: cfg.clone(), key: keys.openai.clone(), base_url: "https://api.openai.com".into(), ffmpeg }
    }

    /// Talks to another server speaking the same API (a proxy, or a test double).
    pub fn with_base_url(mut self, url: &str) -> Self {
        self.base_url = url.trim_end_matches('/').to_string();
        self
    }

    /// The request, and the audio written to `<base>.wav`; no measuring.
    pub(crate) fn fetch(&self, text: &str, base: &Path) -> Result<PathBuf> {
        let key = require_key(self.key.as_deref(), "OPENAI_API_KEY")?;
        let file = with_ext(base, "wav");
        post_to_file(
            &format!("{}/v1/audio/speech", self.base_url),
            &[("authorization", format!("Bearer {key}"))],
            &json!({
                "model": self.cfg.model.as_deref().unwrap_or("gpt-4o-mini-tts"),
                "voice": self.cfg.voice.as_deref().unwrap_or("alloy"),
                "input": text,
                "speed": self.cfg.speed.unwrap_or(1.0),
                "response_format": "wav",
            }),
            &file,
        )?;
        Ok(file)
    }
}

impl VoiceProvider for OpenAiVoice {
    fn id(&self) -> VoiceProviderId {
        VoiceProviderId::Openai
    }

    fn synthesize(&self, text: &str, base: &Path) -> Result<Clip> {
        let file = self.fetch(text, base)?;
        let duration = probe_duration(self.ffmpeg.as_ref(), &file)?;
        Ok(Clip { file, duration })
    }
}
