use std::path::{Path, PathBuf};

use d2d_types::config::{VoiceConfig, VoiceProviderId};
use d2d_types::user::Keys;
use d2d_types::Result;
use serde_json::json;

use super::{Clip, VoiceProvider, post_to_file, probe_duration, require_key, with_ext};
use crate::ffmpeg::FfmpegPath;

const RACHEL: &str = "21m00Tcm4TlvDq8ikWAM"; // public premade voice

/// ElevenLabs text-to-speech, MP3 at 44.1 kHz / 128 kbit/s.
pub struct ElevenLabsVoice {
    cfg: VoiceConfig,
    key: Option<String>,
    base_url: String,
    ffmpeg: Option<FfmpegPath>,
}

impl ElevenLabsVoice {
    pub fn new(cfg: &VoiceConfig, keys: &Keys, ffmpeg: Option<FfmpegPath>) -> Self {
        ElevenLabsVoice { cfg: cfg.clone(), key: keys.elevenlabs.clone(), base_url: "https://api.elevenlabs.io".into(), ffmpeg }
    }

    /// Talks to another server speaking the same API (a proxy, or a test double).
    pub fn with_base_url(mut self, url: &str) -> Self {
        self.base_url = url.trim_end_matches('/').to_string();
        self
    }

    /// The request, and the audio written to `<base>.mp3`; no measuring.
    pub(crate) fn fetch(&self, text: &str, base: &Path) -> Result<PathBuf> {
        let key = require_key(self.key.as_deref(), "ELEVENLABS_API_KEY")?;
        let file = with_ext(base, "mp3");
        let url = format!(
            "{}/v1/text-to-speech/{}?output_format=mp3_44100_128",
            self.base_url,
            encode_uri_component(self.cfg.voice.as_deref().unwrap_or(RACHEL))
        );
        post_to_file(
            &url,
            &[("xi-api-key", key)],
            &json!({
                "text": text,
                "model_id": self.cfg.model.as_deref().unwrap_or("eleven_multilingual_v2"),
                "voice_settings": { "speed": self.cfg.speed.unwrap_or(1.0) },
            }),
            &file,
        )?;
        Ok(file)
    }
}

impl VoiceProvider for ElevenLabsVoice {
    fn id(&self) -> VoiceProviderId {
        VoiceProviderId::Elevenlabs
    }

    fn synthesize(&self, text: &str, base: &Path) -> Result<Clip> {
        let file = self.fetch(text, base)?;
        let duration = probe_duration(self.ffmpeg.as_ref(), &file)?;
        Ok(Clip { file, duration })
    }
}

/// JavaScript's `encodeURIComponent`: everything but letters, digits and `-_.!~*'()` is %-escaped as UTF-8.
pub(crate) fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_ids_are_escaped() {
        assert_eq!(encode_uri_component("21m00Tcm4TlvDq8ikWAM"), "21m00Tcm4TlvDq8ikWAM");
        assert_eq!(encode_uri_component("a b/é"), "a%20b%2F%C3%A9");
    }
}
