use std::path::Path;

use d2d_types::config::{VoiceConfig, VoiceProviderId};
use d2d_types::Result;

use super::{Clip, VoiceProvider};
use crate::ffmpeg::FfmpegPath;

/// The local Kokoro voice (`d2d-kokoro`). This is only the seam: the model, its download and the synthesis live
/// in that crate, behind the `kokoro` Cargo feature.
pub struct KokoroVoice {
    #[cfg_attr(not(feature = "kokoro"), allow(dead_code))]
    voice: String,
    #[cfg_attr(not(feature = "kokoro"), allow(dead_code))]
    speed: f64,
    #[cfg_attr(not(feature = "kokoro"), allow(dead_code))]
    ffmpeg: Option<FfmpegPath>,
}

impl KokoroVoice {
    pub fn new(cfg: &VoiceConfig, ffmpeg: Option<FfmpegPath>) -> Self {
        KokoroVoice { voice: cfg.voice.clone().unwrap_or_else(|| "af_heart".into()), speed: cfg.speed.unwrap_or(1.0), ffmpeg }
    }
}

impl VoiceProvider for KokoroVoice {
    fn id(&self) -> VoiceProviderId {
        VoiceProviderId::Kokoro
    }

    #[cfg(feature = "kokoro")]
    fn synthesize(&self, text: &str, base: &Path) -> Result<Clip> {
        let file = super::with_ext(base, "wav");
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        d2d_kokoro::synthesize(&d2d_kokoro::KokoroRequest { text, voice: &self.voice, speed: self.speed as _, out_wav: &file })?;
        let duration = super::probe_duration(self.ffmpeg.as_ref(), &file)?;
        Ok(Clip { file, duration })
    }

    #[cfg(not(feature = "kokoro"))]
    fn synthesize(&self, _text: &str, _base: &Path) -> Result<Clip> {
        Err(d2d_types::Error::new(
            "This build of diff2demo does not include the local \"kokoro\" voice. Use provider \"say\" (macOS), \"openai\" or \"elevenlabs\", or install a build with Kokoro.",
        ))
    }
}
