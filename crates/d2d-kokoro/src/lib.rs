//! Kokoro text-to-speech for diff2demo.
//!
//! Kokoro is not bundled with the binary. Its three pieces are fetched by
//! `ensure_installed` (called from `diff2demo setup`) and loaded at run time:
//! the ONNX Runtime shared library, the quantised model, and one voice file.
//! espeak-ng, a system tool, turns text into IPA phonemes. Everything here is
//! synchronous; the only long waits are the downloads, which shell out to curl.

mod install;
mod normalize;
mod ort;
mod sha256;
mod text;
mod wav;

use std::path::Path;
use std::sync::Mutex;

use d2d_types::{err, Result};

pub use install::{
    ensure_installed, ensure_model, ensure_runtime, ensure_voice, is_installed, model_installed, runtime_installed, voice_installed,
};

/// Voice used when the caller does not choose one (the TS default).
pub const DEFAULT_VOICE: &str = "af_heart";

/// Voices the TS provider exposes: the `$` table in kokoro-js. Voice files on disk that are not
/// in this list are ignored, matching what the TS build can select.
pub const VOICES: &[&str] = &[
    "af_heart", "af_alloy", "af_aoede", "af_bella", "af_jessica", "af_kore", "af_nicole", "af_nova", "af_river", "af_sarah", "af_sky", "am_adam",
    "am_echo", "am_eric", "am_fenrir", "am_liam", "am_michael", "am_onyx", "am_puck", "am_santa", "bf_emma", "bf_isabella", "bf_alice", "bf_lily",
    "bm_george", "bm_lewis", "bm_daniel", "bm_fable",
];

/// Kokoro-82M's output rate. The model returns waveform samples at this rate.
const SAMPLE_RATE: u32 = 24_000;

/// One synthesis job. `speed` is the playback-rate multiplier (1.0 = normal).
pub struct KokoroRequest<'a> {
    pub text: &'a str,
    pub voice: &'a str,
    pub speed: f32,
    pub out_wav: &'a Path,
}

/// The loaded ONNX session is kept for the process. Creating one is costly, and
/// `Session` is not `Sync`, so a `Mutex` serialises calls. Synthesis is CPU-bound, so
/// the lock costs nothing in practice.
static SESSION: Mutex<Option<ort::Session>> = Mutex::new(None);

/// Synthesise `req.text` with `req.voice` into a 16-bit mono WAV at `req.out_wav`.
pub fn synthesize(req: &KokoroRequest<'_>) -> Result<()> {
    let voice = voice_name(req.voice)?;
    let vocab = text::load_vocab(&install::model_dir().join("tokenizer.json"))?;
    let phonemes = text::to_phonemes(req.text, voice)?;
    let ids = text::tokenize(&phonemes, &vocab);
    let style = install::voice_style(voice, ids.len())?;
    let audio = run_model(&ids, &style, req.speed)?;
    wav::write_pcm16(req.out_wav, &audio, SAMPLE_RATE)
}

/// Releases the loaded model and the ONNX Runtime environment. Call before the process exits:
/// statics are never dropped, and ORT's worker threads must be stopped before the library's own
/// teardown runs, or the process aborts with a libc++ mutex error after the work is done.
pub fn shutdown() {
    if let Ok(mut guard) = SESSION.lock() {
        guard.take();
    }
}

/// Returns the canonical `VOICES` entry, or an error naming the valid choices.
fn voice_name(voice: &str) -> Result<&'static str> {
    VOICES.iter().copied().find(|v| *v == voice).ok_or_else(|| {
        err!("Unknown Kokoro voice \"{voice}\". Choose one of: {}", VOICES.join(", "))
    })
}

fn run_model(ids: &[i64], style: &[f32], speed: f32) -> Result<Vec<f32>> {
    let mut guard = SESSION.lock().map_err(|_| err!("Kokoro session lock was poisoned by an earlier panic"))?;
    if guard.is_none() {
        *guard = Some(ort::Session::load(&install::runtime_lib()?, &install::model_path())?);
    }
    let session = guard.as_ref().ok_or_else(|| err!("Kokoro session was not loaded"))?;
    session.run(ids, style, speed)
}
