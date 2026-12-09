//! Talk-through (GLOSSARY): the author speaks while teaching, and what they say becomes the Narration.
//!
//! Two halves. [`Listening`] records the microphone with the ffmpeg the product already needs, so there is nothing
//! new to install. [`transcribe`] sends the sound to an OpenAI-compatible `/v1/audio/transcriptions` endpoint and
//! reads back the segments with their times; `transcriber.baseUrl` in the config points it at a local Whisper
//! server, which keeps the sound on the machine.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use d2d_types::config::TranscriberConfig;
use d2d_types::http::{FormPart, post_form};
use d2d_types::taught::Spoken;
use d2d_types::user::Keys;
use d2d_types::{Result, err};
use serde_json::Value;

use crate::ffmpeg::FfmpegPath;

/// What ffmpeg reads the microphone from: `DIFF2DEMO_MIC` as `format:device` (e.g. `pulse:default`,
/// `avfoundation::1`, `alsa:hw:0`), else the system's default input. A `DIFF2DEMO_MIC` that names a file plays that
/// file as the microphone, at its own pace (tests, or a recording made elsewhere).
pub fn mic_input() -> Vec<String> {
    let spec = std::env::var("DIFF2DEMO_MIC").ok().filter(|s| !s.trim().is_empty());
    match spec {
        Some(s) if Path::new(&s).is_file() => vec!["-re".into(), "-i".into(), s],
        Some(s) => {
            let (format, device) = s.split_once(':').unwrap_or((s.as_str(), "default"));
            vec!["-f".into(), format.into(), "-i".into(), device.into()]
        }
        None if cfg!(target_os = "macos") => vec!["-f".into(), "avfoundation".into(), "-i".into(), ":default".into()],
        None => vec!["-f".into(), "pulse".into(), "-i".into(), "default".into()],
    }
}

/// A microphone recording in progress: mono 16 kHz WAV, which is what speech models take.
pub struct Listening {
    child: Child,
    file: PathBuf,
    started: Instant,
}

impl Listening {
    /// Starts recording to `file`. Fails at once when ffmpeg cannot open the microphone, with ffmpeg's reason.
    pub fn start(ffmpeg: &FfmpegPath, file: &Path) -> Result<Listening> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut child = Command::new(ffmpeg.path())
            .args(["-y", "-hide_banner", "-loglevel", "error"])
            .args(mic_input())
            .args(["-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"])
            .arg(file)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| err!("ffmpeg could not start to record the microphone: {e}"))?;
        let started = Instant::now();
        // A microphone that cannot be opened (no device, no permission) ends ffmpeg within a moment.
        std::thread::sleep(Duration::from_millis(400));
        if let Ok(Some(status)) = child.try_wait()
            && !status.success()
        {
            let mut why = String::new();
            if let Some(mut e) = child.stderr.take() {
                let _ = std::io::Read::read_to_string(&mut e, &mut why);
            }
            return Err(err!(
                "The microphone could not be recorded: {}. Set DIFF2DEMO_MIC to format:device (e.g. pulse:default, avfoundation::1), or allow microphone access for your terminal.",
                why.lines().last().unwrap_or("ffmpeg stopped").trim()
            ));
        }
        Ok(Listening { child, file: file.to_path_buf(), started })
    }

    /// When recording began, so Action times and speech times share a clock.
    pub fn started(&self) -> Instant {
        self.started
    }

    /// Ends the recording and returns the WAV file.
    pub fn stop(mut self) -> Result<PathBuf> {
        // `q` on stdin is how ffmpeg is asked to finish the file properly.
        if let Some(mut stdin) = self.child.stdin.take() {
            let _ = stdin.write_all(b"q\n");
        }
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
        if !self.file.is_file() || std::fs::metadata(&self.file).map(|m| m.len()).unwrap_or(0) < 64 {
            return Err(err!("Nothing was recorded from the microphone"));
        }
        Ok(self.file.clone())
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        // Reached only when `stop` was not called: an error on the way. Never leave ffmpeg holding the microphone.
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Whether a Talk-through can be transcribed with this config and these keys, and if not, what to do.
pub fn transcriber_ready(cfg: Option<&TranscriberConfig>, keys: &Keys) -> Result<()> {
    let local = cfg.and_then(|c| c.base_url.as_deref()).is_some_and(|u| !u.is_empty());
    if local || keys.openai.as_deref().is_some_and(|k| !k.is_empty()) {
        return Ok(());
    }
    Err(err!(
        "A Talk-through needs a transcriber: set OPENAI_API_KEY, or point \"transcriber\": {{ \"baseUrl\": \"http://localhost:8000\" }} in diff2demo.config.json at a local Whisper server (any OpenAI-compatible /v1/audio/transcriptions)."
    ))
}

/// The words in `wav` with their times. `offset_ms` is added to every time: how long after the watching began the
/// microphone started.
pub fn transcribe(cfg: Option<&TranscriberConfig>, keys: &Keys, wav: &Path, offset_ms: u64) -> Result<Vec<Spoken>> {
    transcriber_ready(cfg, keys)?;
    let base = cfg.and_then(|c| c.base_url.as_deref()).filter(|u| !u.is_empty()).unwrap_or("https://api.openai.com");
    let model = cfg.and_then(|c| c.model.as_deref()).filter(|m| !m.is_empty()).unwrap_or("whisper-1");
    let mut headers = Vec::new();
    if let Some(key) = keys.openai.as_deref().filter(|k| !k.is_empty()) {
        headers.push(("authorization".to_string(), format!("Bearer {key}")));
    }
    let url = format!("{}/v1/audio/transcriptions", base.trim_end_matches('/'));
    let answer = post_form(
        &url,
        &headers,
        &[
            ("file", FormPart::File(wav)),
            ("model", FormPart::Text(model)),
            ("response_format", FormPart::Text("verbose_json")),
            ("timestamp_granularities[]", FormPart::Text("segment")),
        ],
        600,
    )?;
    Ok(spoken_from(&answer, offset_ms))
}

/// Segments of a `verbose_json` transcription. A server that answers with text only gives one segment.
pub fn spoken_from(answer: &Value, offset_ms: u64) -> Vec<Spoken> {
    let ms = |v: Option<&Value>| (v.and_then(Value::as_f64).unwrap_or(0.0).max(0.0) * 1000.0) as u64 + offset_ms;
    let segments: Vec<Spoken> = answer
        .get("segments")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|s| {
                    let text = s.get("text")?.as_str()?.trim().to_string();
                    (!text.is_empty()).then(|| Spoken { start_ms: ms(s.get("start")), end_ms: ms(s.get("end")), text })
                })
                .collect()
        })
        .unwrap_or_default();
    if !segments.is_empty() {
        return segments;
    }
    match answer.get("text").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) {
        Some(text) => vec![Spoken { start_ms: offset_ms, end_ms: ms(answer.get("duration")), text: text.to_string() }],
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn segments_are_read_with_the_offset_and_text_alone_is_one_segment() {
        let a = json!({"text": "Open it. Run it.", "segments": [
            {"start": 0.5, "end": 1.25, "text": " Open it."}, {"start": 3.0, "end": 4.0, "text": "Run it. "}, {"start": 5.0, "end": 6.0, "text": "  "}]});
        assert_eq!(
            spoken_from(&a, 1000),
            vec![
                Spoken { start_ms: 1500, end_ms: 2250, text: "Open it.".into() },
                Spoken { start_ms: 4000, end_ms: 5000, text: "Run it.".into() }
            ]
        );
        let b = json!({"text": " Just this. ", "duration": 2.0});
        assert_eq!(spoken_from(&b, 0), vec![Spoken { start_ms: 0, end_ms: 2000, text: "Just this.".into() }]);
        assert!(spoken_from(&json!({}), 0).is_empty());
    }

    #[test]
    fn a_transcriber_needs_a_key_or_a_local_server() {
        let none = Keys::default();
        assert!(transcriber_ready(None, &none).is_err());
        let local = TranscriberConfig { model: None, base_url: Some("http://localhost:8000".into()) };
        assert!(transcriber_ready(Some(&local), &none).is_ok());
        let key = Keys { openai: Some("sk-x".into()), ..Keys::default() };
        assert!(transcriber_ready(None, &key).is_ok());
    }
}
