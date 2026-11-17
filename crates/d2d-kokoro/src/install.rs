//! Where Kokoro's pieces live on disk, and how they get there.
//!
//! Everything is pinned by SHA-256 (or byte length for voices) because we load native code
//! (ONNX Runtime) and feed model output into the pipeline; an unpinned download could swap
//! either. A mismatch deletes the file and fails, so setup never leaves a bad copy behind.

use std::path::{Path, PathBuf};
use std::process::Command;

use d2d_types::user::user_dir;
use d2d_types::util::Log;
use d2d_types::{err, Result};

use crate::sha256::file_sha256;
use crate::text::espeak_bin;
use crate::voice_name;

const MODEL_REPO: &str = "onnx-community/Kokoro-82M-v1.0-ONNX";
const MODEL_URL: &str = "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/main";
const MODEL_FILE: &str = "onnx/model_quantized.onnx";
const MODEL_SHA256: &str = "fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478";
const MODEL_BYTES: u64 = 92_361_116;
const TOKENIZER_SHA256: &str = "77a02c8e164413299b4b4c403b14f8e0e1c1b727db4d46a09d6327b861060a34";

/// A voice is `[510, 256]` float32 (little-endian): one 256-wide style row per token count.
const VOICE_BYTES: u64 = 510 * 256 * 4;

/// Matches the `onnxruntime-node` 1.21.0 the TS build uses. 1.21.1 is not published as an
/// archive, so 1.21.0 is the newest release we can pin.
const ORT_VERSION: &str = "1.21.0";

/// Returns the release-archive platform name and its SHA-256, or an error on platforms we
/// have not pinned. Windows is excluded because the TS build did not target it either.
fn ort_archive() -> Result<(&'static str, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok(("osx-arm64", "5c3f2064ee97eb7774e87f396735c8eada7287734f1bb7847467ad30d4036115")),
        ("macos", "x86_64") => Ok(("osx-x86_64", "8305afd2d75ee5702844a23b099d41885af30ad3d1b4cf3d8d795e3d8c1f9396")),
        ("linux", "x86_64") => Ok(("linux-x64", "7485c7e7aac6501b27e353dcbe068e45c61ab51fbaf598d13970dfae669d20bf")),
        ("linux", "aarch64") => Ok(("linux-aarch64", "4508084bde1232ee1ab4b6fad2155be0ea2ccab1c1aae9910ddb3fb68a60805e")),
        (os, arch) => Err(err!("Kokoro has no ONNX Runtime build pinned for {os}-{arch}")),
    }
}

/// Shared-library file name inside the archive's `lib/` directory, for this platform.
fn ort_lib_name() -> Result<String> {
    match std::env::consts::OS {
        "macos" => Ok(format!("libonnxruntime.{ORT_VERSION}.dylib")),
        "linux" => Ok(format!("libonnxruntime.so.{ORT_VERSION}")),
        os => Err(err!("Kokoro has no ONNX Runtime library name for {os}")),
    }
}

pub fn model_dir() -> PathBuf {
    user_dir().join("models").join(MODEL_REPO)
}

pub fn model_path() -> PathBuf {
    model_dir().join(MODEL_FILE)
}

fn voice_path(voice: &str) -> PathBuf {
    model_dir().join("voices").join(format!("{voice}.bin"))
}

fn runtime_dir() -> PathBuf {
    user_dir().join("runtime").join("onnxruntime").join(ORT_VERSION)
}

/// `ORT_DYLIB_PATH` overrides the installed runtime. Power users can point it at a
/// runtime they built or already have; setup then skips the download.
fn env_runtime() -> Option<PathBuf> {
    std::env::var_os("ORT_DYLIB_PATH").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Path of the ONNX Runtime library to load, from `ORT_DYLIB_PATH` or the installed copy.
pub(crate) fn runtime_lib() -> Result<PathBuf> {
    let lib = match env_runtime() {
        Some(p) => p,
        None => runtime_dir().join(ort_lib_name()?),
    };
    if lib.is_file() {
        Ok(lib)
    } else {
        Err(err!("Kokoro runtime not found at {}; run `diff2demo setup`", lib.display()))
    }
}

pub(crate) fn voice_style(voice: &str, token_count: usize) -> Result<Vec<f32>> {
    let path = voice_path(voice);
    let bytes = std::fs::read(&path).map_err(|e| err!("Kokoro voice {voice} not found at {} ({e}); run `diff2demo setup`", path.display()))?;
    if bytes.len() as u64 != VOICE_BYTES {
        return Err(err!("Kokoro voice file {} is {} bytes, expected {VOICE_BYTES}; delete it and rerun setup", path.display(), bytes.len()));
    }
    // Row index is the TS `256 * min(max(ntokens - 2, 0), 509)`: the 2 wrapper tokens are
    // not part of the content length the voice was trained on.
    let row = token_count.saturating_sub(2).min(509);
    Ok(bytes[row * 1024..(row + 1) * 1024].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

/// True when the ONNX Runtime library is present (installed or named by `ORT_DYLIB_PATH`).
pub fn runtime_installed() -> bool {
    runtime_lib().is_ok()
}

/// True when the model and its tokenizer are present.
pub fn model_installed() -> bool {
    model_path().is_file() && model_dir().join("tokenizer.json").is_file()
}

/// True when the voice file for `voice` has been downloaded.
pub fn voice_installed(voice: &str) -> bool {
    voice_path(voice).is_file()
}

/// True when every piece `synthesize` needs is present on disk. This does not check hashes;
/// `ensure_installed` does that.
pub fn is_installed(voice: &str) -> bool {
    runtime_lib().is_ok()
        && model_path().is_file()
        && model_dir().join("tokenizer.json").is_file()
        && voice_path(voice).is_file()
        && espeak_bin().is_ok()
}

/// Make everything `synthesize(voice)` needs available: the runtime, model, tokenizer, the voice,
/// and the espeak-ng prerequisite. Called from `diff2demo setup`.
pub fn ensure_installed(voice: &str, log: &Log) -> Result<()> {
    espeak_bin()?;
    ensure_runtime(log)?;
    ensure_model(log)?;
    ensure_voice(voice, log)
}

/// Install ONNX Runtime from the pinned GitHub release archive, unless `ORT_DYLIB_PATH` names one.
pub fn ensure_runtime(log: &Log) -> Result<()> {
    if env_runtime().is_some() {
        return runtime_lib().map(|_| ());
    }
    if runtime_dir().join(ort_lib_name()?).is_file() {
        return Ok(());
    }
    let (platform, sha) = ort_archive()?;
    let url = format!("https://github.com/microsoft/onnxruntime/releases/download/v{ORT_VERSION}/onnxruntime-{platform}-{ORT_VERSION}.tgz");
    let dir = runtime_dir();
    let archive = dir.join("onnxruntime.tgz");
    fetch(&url, &archive, &Pin { sha256: Some(sha), bytes: None }, log)?;
    log(&format!("Extracting ONNX Runtime {ORT_VERSION}"));
    let member = format!("onnxruntime-{platform}-{ORT_VERSION}/lib/{}", ort_lib_name()?);
    // `--strip-components=2` drops `<root>/lib/`, so the library lands directly in `runtime_dir`.
    let status = Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&dir)
        .args(["--strip-components=2", &member])
        .output()
        .map_err(|e| err!("tar is required to unpack ONNX Runtime ({e})"))?;
    let _ = std::fs::remove_file(&archive);
    if !status.status.success() {
        return Err(err!("Unpacking ONNX Runtime failed: {}", String::from_utf8_lossy(&status.stderr).trim()));
    }
    runtime_lib().map(|_| ())
}

/// Fetch the model and its tokenizer into `model_dir`.
pub fn ensure_model(log: &Log) -> Result<()> {
    fetch(&format!("{MODEL_URL}/{MODEL_FILE}"), &model_path(), &Pin { sha256: Some(MODEL_SHA256), bytes: Some(MODEL_BYTES) }, log)?;
    fetch(&format!("{MODEL_URL}/tokenizer.json"), &model_dir().join("tokenizer.json"), &Pin { sha256: Some(TOKENIZER_SHA256), bytes: None }, log)
}

/// Fetch one voice file. Voices are only pinned by byte length (the voice table is
/// fixed-shape), so an unexpected size is caught but not a hash.
pub fn ensure_voice(voice: &str, log: &Log) -> Result<()> {
    let voice = voice_name(voice)?;
    fetch(&format!("{MODEL_URL}/voices/{voice}.bin"), &voice_path(voice), &Pin { sha256: None, bytes: Some(VOICE_BYTES) }, log)
}

/// What a downloaded file must match. `None` means "not pinned".
struct Pin<'a> {
    sha256: Option<&'a str>,
    bytes: Option<u64>,
}

/// Download `url` to `dest` unless `dest` already matches the pin. On a mismatch the file is
/// deleted, so the next run downloads it again instead of trusting a bad copy.
fn fetch(url: &str, dest: &Path, pin: &Pin<'_>, log: &Log) -> Result<()> {
    if verify(dest, pin).is_ok() {
        return Ok(());
    }
    log(&format!("Downloading {}", dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    d2d_types::http::download(url, dest, &[], true)?;
    verify(dest, pin).inspect_err(|_| {
        let _ = std::fs::remove_file(dest);
    })
}

fn verify(path: &Path, pin: &Pin<'_>) -> Result<()> {
    let meta = std::fs::metadata(path).map_err(|e| err!("{} is missing ({e})", path.display()))?;
    if let Some(bytes) = pin.bytes {
        if meta.len() != bytes {
            return Err(err!("{} is {} bytes, expected {bytes}", path.display(), meta.len()));
        }
    }
    if let Some(want) = pin.sha256 {
        let got = file_sha256(path)?;
        if got != want {
            return Err(err!("{} has SHA-256 {got}, expected {want}; it was deleted, rerun setup", path.display()));
        }
    }
    Ok(())
}
