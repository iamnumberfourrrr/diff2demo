//! Synthesises a sentence with the real runtime, model and voice. It needs `diff2demo setup`
//! (or `ensure_installed`) and espeak-ng; without them it prints why and passes.

use d2d_kokoro::{is_installed, synthesize, KokoroRequest, DEFAULT_VOICE};

/// Peak amplitude a spoken sentence reaches: about 5% of full scale, well above silence.
const MIN_PEAK: u16 = 1638;

#[test]
fn synthesizes_a_spoken_wav() {
    if d2d_types::util::which("espeak-ng").is_none() {
        eprintln!("skipped: espeak-ng is not on PATH");
        return;
    }
    if !is_installed(DEFAULT_VOICE) {
        eprintln!("skipped: Kokoro runtime, model or voice is not installed (run `diff2demo setup`)");
        return;
    }
    let out = std::env::temp_dir().join(format!("d2d-kokoro-test-{}.wav", std::process::id()));
    synthesize(&KokoroRequest { text: "Hello from the Rust build.", voice: DEFAULT_VOICE, speed: 1.0, out_wav: &out })
        .expect("synthesis should succeed");
    // Without this the test binary aborts at exit: see `d2d_kokoro::shutdown`.
    d2d_kokoro::shutdown();
    let bytes = std::fs::read(&out).expect("WAV should be written");
    let _ = std::fs::remove_file(&out);

    assert_eq!(&bytes[0..4], b"RIFF");
    let samples = (bytes.len() - 44) / 2;
    let seconds = samples as f64 / 24_000.0;
    assert!((1.0..4.0).contains(&seconds), "duration {seconds:.2}s outside 1-4 s");
    let peak = bytes[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max().unwrap_or(0);
    assert!(peak >= MIN_PEAK, "peak {peak} below {MIN_PEAK}: output is near silence");
}
