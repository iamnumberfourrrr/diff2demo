//! Voice providers: text in, an audio file and its length out. Which one a project uses is `ProjectConfig.voice`.

mod elevenlabs;
mod kokoro;
mod openai;
mod say;

use std::path::{Path, PathBuf};

use d2d_types::config::{VoiceConfig, VoiceProviderId};
use d2d_types::http::{Request, request};
use d2d_types::user::Keys;
use d2d_types::{Result, err};

pub use elevenlabs::ElevenLabsVoice;
pub use kokoro::KokoroVoice;
pub use openai::OpenAiVoice;
pub use say::SayVoice;

use crate::ffmpeg::FfmpegPath;

/// One synthesized Narration line.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// Audio file ffmpeg can read.
    pub file: PathBuf,
    /// Seconds.
    pub duration: f64,
}

pub trait VoiceProvider: Send + Sync {
    fn id(&self) -> VoiceProviderId;
    /// Writes `<base>.<ext>` and returns it with its measured duration.
    fn synthesize(&self, text: &str, base: &Path) -> Result<Clip>;
}

/// The voice of a project that configures none (`DEFAULT_VOICE` in the TypeScript version): local Kokoro.
pub fn default_voice() -> VoiceConfig {
    VoiceConfig { provider: VoiceProviderId::Kokoro, voice: Some("af_heart".into()), model: None, speed: Some(1.0) }
}

/// The provider `cfg` names. ffmpeg (to measure the clips) is looked up when the first clip is made.
pub fn create_voice(cfg: &VoiceConfig, keys: &Keys) -> Box<dyn VoiceProvider> {
    create_voice_with(cfg, keys, None)
}

/// [`create_voice`] with a known ffmpeg instead of resolving one.
pub fn create_voice_with(cfg: &VoiceConfig, keys: &Keys, ffmpeg: Option<FfmpegPath>) -> Box<dyn VoiceProvider> {
    match cfg.provider {
        VoiceProviderId::Kokoro => Box::new(KokoroVoice::new(cfg, ffmpeg)),
        VoiceProviderId::Say => Box::new(SayVoice::new(cfg, ffmpeg)),
        VoiceProviderId::Openai => Box::new(OpenAiVoice::new(cfg, keys, ffmpeg)),
        VoiceProviderId::Elevenlabs => Box::new(ElevenLabsVoice::new(cfg, keys, ffmpeg)),
    }
}

/// The name a provider has in `diff2demo.config.json`.
pub fn provider_name(id: VoiceProviderId) -> &'static str {
    match id {
        VoiceProviderId::Kokoro => "kokoro",
        VoiceProviderId::Say => "say",
        VoiceProviderId::Openai => "openai",
        VoiceProviderId::Elevenlabs => "elevenlabs",
    }
}

/// Audio duration in seconds, read from ffmpeg's `Duration:` banner (`ffmpeg` resolved when `None`).
pub fn probe_duration(ffmpeg: Option<&FfmpegPath>, file: &Path) -> Result<f64> {
    match ffmpeg {
        Some(f) => f.probe_duration(file),
        None => FfmpegPath::resolve()?.probe_duration(file),
    }
}

pub(crate) fn require_key(key: Option<&str>, env_var: &str) -> Result<String> {
    match key {
        Some(k) if !k.is_empty() => Ok(k.to_string()),
        _ => Err(err!("Missing API key: set {env_var} in the environment or the nearest .env")),
    }
}

/// `host[:port]` of a URL, for error messages.
fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// POST JSON, require 2xx, write the response bytes to `file`.
pub(crate) fn post_to_file(url: &str, headers: &[(&str, String)], body: &serde_json::Value, file: &Path) -> Result<()> {
    let mut h: Vec<(String, String)> = vec![("content-type".into(), "application/json".into())];
    h.extend(headers.iter().map(|(k, v)| (k.to_string(), v.clone())));
    let res = request(&Request {
        method: "POST".into(),
        url: url.into(),
        headers: h,
        body: Some(serde_json::to_vec(body)?),
        timeout_secs: 0,
    })?;
    if !res.ok() {
        return Err(err!("{} responded {}: {}", host_of(url), res.status, res.text()));
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, &res.body)?;
    Ok(())
}

/// `<base>.<ext>`: `base` is a path without extension, and may itself contain dots.
pub(crate) fn with_ext(base: &Path, ext: &str) -> PathBuf {
    let mut s = base.as_os_str().to_owned();
    s.push(".");
    s.push(ext);
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_is_cut_from_the_url() {
        assert_eq!(host_of("https://api.openai.com/v1/audio/speech"), "api.openai.com");
        assert_eq!(host_of("http://127.0.0.1:8080/x?y=1"), "127.0.0.1:8080");
    }

    #[test]
    fn missing_key_says_where_to_set_it() {
        let e = require_key(None, "OPENAI_API_KEY").unwrap_err();
        assert_eq!(e.0, "Missing API key: set OPENAI_API_KEY in the environment or the nearest .env");
        assert!(require_key(Some(""), "X").is_err());
        assert_eq!(require_key(Some("k"), "X").unwrap(), "k");
    }

    #[test]
    fn extensions_are_appended_not_replaced() {
        assert_eq!(with_ext(Path::new("/w/step.01"), "wav"), PathBuf::from("/w/step.01.wav"));
    }

    #[test]
    fn default_voice_is_kokoro() {
        let v = default_voice();
        assert_eq!((v.provider, v.voice.as_deref(), v.speed), (VoiceProviderId::Kokoro, Some("af_heart"), Some(1.0)));
    }
}
