//! End-to-end check: installs whatever is missing under `DIFF2DEMO_HOME`, then synthesises one
//! sentence with the default voice. Usage: `cargo run -p d2d-kokoro --example e2e -- <out.wav>`.

use std::path::PathBuf;

use d2d_kokoro::{ensure_model, ensure_runtime, ensure_voice, synthesize, KokoroRequest, DEFAULT_VOICE};
use d2d_types::util::stderr_log;

fn main() -> d2d_types::Result<()> {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "/tmp/kokoro-e2e.wav".into()));
    let log = stderr_log();
    ensure_runtime(&log)?;
    ensure_model(&log)?;
    ensure_voice(DEFAULT_VOICE, &log)?;
    synthesize(&KokoroRequest { text: "Hello from the Rust build.", voice: DEFAULT_VOICE, speed: 1.0, out_wav: &out })?;
    d2d_kokoro::shutdown();
    eprintln!("wrote {}", out.display());
    Ok(())
}
