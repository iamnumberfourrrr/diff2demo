//! Narration: every Step's text spoken once, with a content-addressed cache so an unchanged line is never
//! synthesized (or paid for) twice.

use std::collections::HashMap;
use std::path::Path;

use d2d_types::config::VoiceConfig;
use d2d_types::plan::Plan;
use d2d_types::{Cancel, Log, Result};
use serde::{Deserialize, Serialize};

use crate::digest::digest;
use crate::voice::{Clip, VoiceProvider, provider_name};

#[derive(Serialize, Deserialize)]
struct CacheMeta {
    /// With its dot: `.wav`.
    ext: String,
    duration: f64,
}

/// Cache key of one request: identical (provider, voice, model, speed, text) share audio.
pub fn cache_key(cfg: &VoiceConfig, text: &str) -> String {
    let parts = serde_json::json!([
        provider_name(cfg.provider),
        cfg.voice.as_deref().unwrap_or(""),
        cfg.model.as_deref().unwrap_or(""),
        cfg.speed.unwrap_or(1.0),
        text
    ]);
    digest(&parts.to_string())[..32].to_string()
}

/// Synthesizes one Narration clip to `base` (extension chosen by the provider).
/// With `cache_dir`, identical requests reuse the stored audio.
pub fn narrate_clip(
    voice: &dyn VoiceProvider,
    cfg: &VoiceConfig,
    text: &str,
    base: &Path,
    cache_dir: Option<&Path>,
) -> Result<Clip> {
    if let Some(dir) = base.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let Some(cache) = cache_dir else { return voice.synthesize(text, base) };
    let key = cache_key(cfg, text);
    let meta = cache.join(format!("{key}.json"));
    if let Some(m) = std::fs::read(&meta).ok().and_then(|b| serde_json::from_slice::<CacheMeta>(&b).ok()) {
        let stored = cache.join(format!("{key}{}", m.ext));
        let mut name = base.as_os_str().to_owned();
        name.push(&m.ext);
        let file = std::path::PathBuf::from(name);
        // A cache entry whose audio is gone is a miss, not an error.
        if std::fs::copy(&stored, &file).is_ok() {
            return Ok(Clip { file, duration: m.duration });
        }
    }
    let clip = voice.synthesize(text, base)?;
    let ext = clip.file.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    std::fs::create_dir_all(cache)?;
    std::fs::copy(&clip.file, cache.join(format!("{key}{ext}")))?;
    std::fs::write(&meta, serde_json::to_vec(&CacheMeta { ext, duration: clip.duration })?)?;
    Ok(clip)
}

/// One clip per Step of `plan`, in order, written to `dir/narration-<n>.<ext>`. Steps with the same Narration
/// share one clip. Stops at the first voice failure (a voice problem is never a Step problem).
pub fn narrate(
    plan: &Plan,
    voice: &dyn VoiceProvider,
    cfg: &VoiceConfig,
    dir: &Path,
    cache_dir: Option<&Path>,
    log: &Log,
    cancel: &Cancel,
) -> Result<Vec<Clip>> {
    let voice_name = cfg.voice.as_deref().map(|v| format!(" ({v})")).unwrap_or_default();
    log(&format!("• Narrating with {}{voice_name} …", provider_name(cfg.provider)));
    let mut made: HashMap<&str, Clip> = HashMap::new();
    let mut clips = Vec::with_capacity(plan.steps.len());
    for step in &plan.steps {
        cancel.check()?;
        let clip = match made.get(step.narration.as_str()) {
            Some(c) => c.clone(),
            None => {
                let base = dir.join(format!("narration-{}", made.len()));
                let c = narrate_clip(voice, cfg, &step.narration, &base, cache_dir)?;
                made.insert(&step.narration, c.clone());
                c
            }
        };
        clips.push(clip);
    }
    Ok(clips)
}
