//! The committed per-repo config (ADR 0006). Secrets and Auth Profile contents never live here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::device::{AppConfig, DevicePreset, device_names, device_preset};
use crate::{Error, Result};

pub const CONFIG_FILE: &str = "diff2demo.config.json";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum BrowserSource {
    /// A clean browser.
    #[default]
    Launch,
    /// A tab in the author's running Chrome (CDP endpoint).
    Attach,
    /// A browser service reached over CDP.
    Remote,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct BrowserConfig {
    pub source: BrowserSource,
    /// attach: "auto" (default) = the everyday Chrome once remote debugging is on at chrome://inspect/#remote-debugging,
    /// or a CDP http/ws endpoint. remote: a CDP http/ws endpoint.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub endpoint: Option<String>,
    /// launch: show the browser window.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub headed: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum VoiceProviderId {
    Kokoro,
    Say,
    Openai,
    Elevenlabs,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct VoiceConfig {
    pub provider: VoiceProviderId,
    /// Provider voice id: kokoro "af_heart", say "Samantha", openai "alloy", elevenlabs voice id.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub voice: Option<String>,
    /// Provider model, where the provider has several.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub model: Option<String>,
    /// 1 = normal speaking rate.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub speed: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum PlannerProviderId {
    Anthropic,
    Openai,
    Openrouter,
    ClaudeCode,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlannerConfig {
    pub provider: PlannerProviderId,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub model: Option<String>,
    /// openai: any OpenAI-compatible endpoint. anthropic: API base override. openrouter: endpoint override.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub base_url: Option<String>,
}

/// Who turns a Talk-through's sound into words: an OpenAI-compatible `/v1/audio/transcriptions` endpoint.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TranscriberConfig {
    /// Default `whisper-1`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub model: Option<String>,
    /// Another server speaking the same API, e.g. a local Whisper server at `http://localhost:8000`. Default: OpenAI.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub base_url: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectConfig {
    /// Base URL of the running Target App. May be empty when the config films an `app` instead.
    #[serde(default)]
    pub url: String,
    /// Command that starts the Target App from the repo root; skipped when `url` already responds.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub start: Option<String>,
    /// Globs (git pathspec glob syntax) whose changes count as UI. Empty: the whole Change.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub ui_paths: Option<Vec<String>>,
    /// Named Stages: pages the Target App serves to host surfaces that can't be visited directly. Name → path.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub stages: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub viewport: Option<Viewport>,
    /// Mobile web: show the page as this phone (`iphone-16`, `pixel-8`, …; see `device::DEVICE_PRESETS`).
    /// Overrides `viewport`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub device: Option<String>,
    /// Native Platforms: the Android or iOS app to film (ADR 0013).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub app: Option<AppConfig>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub browser: Option<BrowserConfig>,
    /// Auth Profile name (contents live in the user directory).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub auth_profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub voice: Option<VoiceConfig>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub planner: Option<PlannerConfig>,
    /// Talk-through: who transcribes what the author says while teaching.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub transcriber: Option<TranscriberConfig>,
    /// Most Repairs per recording run.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub repair_attempts: Option<u32>,
    /// Width of the output video, px.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub out_width: Option<u32>,
}

impl ProjectConfig {
    pub fn new(url: impl Into<String>) -> Self {
        ProjectConfig {
            url: url.into(),
            start: None,
            ui_paths: None,
            stages: None,
            viewport: None,
            device: None,
            app: None,
            browser: None,
            auth_profile: None,
            voice: None,
            planner: None,
            transcriber: None,
            repair_attempts: None,
            out_width: None,
        }
    }
}

impl ProjectConfig {
    /// The phone preset `device` names; an error when it names none.
    pub fn device_preset(&self) -> Result<Option<DevicePreset>> {
        match self.device.as_deref().filter(|d| !d.trim().is_empty()) {
            None => Ok(None),
            Some(name) => device_preset(name)
                .map(Some)
                .ok_or_else(|| Error(format!("Unknown device \"{name}\" (known: {})", device_names()))),
        }
    }

    /// The viewport pages are shown at: the device preset's, else `viewport`, else the default.
    pub fn effective_viewport(&self) -> Viewport {
        match self.device_preset() {
            Ok(Some(d)) => d.viewport,
            _ => self.viewport.unwrap_or(DEFAULT_VIEWPORT),
        }
    }
}

pub const DEFAULT_VIEWPORT: Viewport = Viewport { width: 1920, height: 1080 };
pub const DEFAULT_REPAIR_ATTEMPTS: u32 = 2;
pub const DEFAULT_OUT_WIDTH: u32 = 1920;

pub fn config_path(repo: &Path) -> PathBuf {
    repo.join(CONFIG_FILE)
}

/// `None` when the repo has no config file.
pub fn load_config(repo: &Path) -> Result<Option<ProjectConfig>> {
    let file = config_path(repo);
    if !file.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&file)?;
    let raw: Value = serde_json::from_str(&text).map_err(|e| Error(format!("{}: {e}", file.display())))?;
    parse_config(&raw).map(Some).map_err(|e| Error(format!("{}: {e}", file.display())))
}

/// Checks a config object the way the author would want to be told, then reads it.
pub fn parse_config(raw: &Value) -> Result<ProjectConfig> {
    let c = raw
        .as_object()
        .filter(|c| c.get("url").is_some_and(Value::is_string) || c.get("app").is_some_and(Value::is_object));
    let Some(c) = c else {
        return Err(Error::new("\"url\" (base URL of the Target App) is required, or \"app\" for an Android or iOS app"));
    };
    if let Some(d) = c.get("device").and_then(Value::as_str)
        && device_preset(d).is_none()
    {
        return Err(Error(format!("Unknown device \"{d}\" (known: {})", device_names())));
    }
    if let Some(u) = c.get("uiPaths")
        && !matches!(u, Value::Array(l) if l.iter().all(Value::is_string))
    {
        return Err(Error::new("\"uiPaths\" must be an array of globs"));
    }
    if let Some(k) = c.keys().find(|k| {
        let k = k.to_lowercase();
        ["key", "token", "secret", "password"].iter().any(|w| k.contains(w))
    }) {
        return Err(Error(format!(
            "\"{k}\" looks like a secret; keep provider keys in the environment or the user directory, never in the repo"
        )));
    }
    serde_json::from_value(raw.clone()).map_err(|e| Error::new(e.to_string()))
}

pub fn write_config(repo: &Path, cfg: &ProjectConfig) -> Result<PathBuf> {
    let file = config_path(repo);
    std::fs::write(&file, serde_json::to_string_pretty(cfg)? + "\n")?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_repos_own_config_reads() {
        let c = parse_config(&json!({
            "url": "http://localhost:5173", "uiPaths": ["src/**"], "viewport": {"width": 1280, "height": 720},
            "browser": {"source": "attach", "endpoint": "auto"},
            "voice": {"provider": "kokoro", "voice": "af_heart", "speed": 1},
            "planner": {"provider": "claude-code"}, "repairAttempts": 2, "outWidth": 1920
        }))
        .unwrap();
        assert_eq!(c.browser.unwrap().source, BrowserSource::Attach);
        assert_eq!(c.planner.unwrap().provider, PlannerProviderId::ClaudeCode);
    }

    #[test]
    fn an_app_config_needs_no_url_and_devices_are_checked() {
        let c = parse_config(&serde_json::json!({"app": {"platform": "android", "id": "com.example.app"}})).unwrap();
        assert_eq!(c.app.unwrap().platform, crate::device::Platform::Android);
        let e = parse_config(&serde_json::json!({"url": "http://a", "device": "nokia"})).unwrap_err().0;
        assert!(e.contains("Unknown device \"nokia\""), "{e}");
        let c = parse_config(&serde_json::json!({"url": "http://a", "device": "iphone-16"})).unwrap();
        assert_eq!(c.effective_viewport(), Viewport { width: 393, height: 852 });
    }

    #[test]
    fn secrets_are_refused() {
        let e = parse_config(&json!({"url": "x", "apiKey": "sk-1"})).unwrap_err().0;
        assert!(e.contains("looks like a secret"));
        assert!(parse_config(&json!({})).is_err());
    }
}
