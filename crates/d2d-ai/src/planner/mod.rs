//! Planners: the model side of authoring. A planner gets a system prompt and a task prompt, reads the
//! repository (through its own tool loop, or the CLI's), and answers with text, normally a Plan as JSON.
//!
//! Providers: `anthropic`, `openai` (also OpenRouter and any OpenAI-compatible endpoint, e.g. Ollama) and
//! `claude-code` (the local `claude -p` CLI). The HTTP providers share the retry rules in `http`.

mod agent_loop;
mod anthropic;
mod claude_code;
mod http;
mod openai;
mod tools;

use std::path::Path;

use d2d_types::config::{PlannerConfig, PlannerProviderId};
use d2d_types::user::Keys;
use d2d_types::util::{Cancel, Log, which};
use d2d_types::{Error, Result};
use serde_json::Value;

/// One planner call. Borrowed so callers keep ownership of prompts and the repo path.
pub struct PlannerRequest<'a> {
    pub system: &'a str,
    pub prompt: &'a str,
    /// The repository the planner may read. Tool-loop planners confine every path to it.
    pub cwd: &'a Path,
    pub log: &'a Log,
    pub cancel: &'a Cancel,
}

/// A model provider. `run` returns the model's final text (the caller extracts the JSON).
pub trait Planner: Send + Sync {
    fn id(&self) -> PlannerProviderId;
    fn run(&self, req: &PlannerRequest<'_>) -> Result<String>;
}

/// The model a provider uses when the config names none (`None`: the provider has its own, e.g. Claude Code).
pub fn default_model(provider: PlannerProviderId) -> Option<&'static str> {
    match provider {
        PlannerProviderId::Anthropic => Some(anthropic::DEFAULT_MODEL),
        PlannerProviderId::Openai => Some(openai::DEFAULT_MODEL),
        PlannerProviderId::Openrouter => Some(openai::OPENROUTER_MODEL),
        PlannerProviderId::ClaudeCode => None,
    }
}

/// Build the planner a `PlannerConfig` names, reading its key from `keys`.
pub fn create_planner(cfg: &PlannerConfig, keys: &Keys) -> Result<Box<dyn Planner>> {
    match cfg.provider {
        PlannerProviderId::Anthropic => {
            let key = non_empty(&keys.anthropic)
                .ok_or_else(|| Error("anthropic planner needs ANTHROPIC_API_KEY (env or the nearest .env)".into()))?;
            Ok(anthropic::create(cfg, key))
        }
        PlannerProviderId::Openai => openai::create(cfg, non_empty(&keys.openai)),
        PlannerProviderId::Openrouter => openai::create(cfg, non_empty(&keys.openrouter)),
        PlannerProviderId::ClaudeCode => Ok(claude_code::create(cfg)),
    }
}

/// The first planner the user has a key or CLI for. Key order matches the TS: OpenRouter, Anthropic, OpenAI, then Claude Code.
pub fn default_planner_config(keys: &Keys) -> Result<PlannerConfig> {
    let provider = if non_empty(&keys.openrouter).is_some() {
        PlannerProviderId::Openrouter
    } else if non_empty(&keys.anthropic).is_some() {
        PlannerProviderId::Anthropic
    } else if non_empty(&keys.openai).is_some() {
        PlannerProviderId::Openai
    } else if which("claude").is_some() {
        PlannerProviderId::ClaudeCode
    } else {
        return Err(Error(
            [
                "No planner available. Choose one:",
                "  \u{2022} anthropic: set ANTHROPIC_API_KEY (env or the nearest .env)",
                "  \u{2022} openai: set OPENAI_API_KEY (env or the nearest .env)",
                "  \u{2022} openrouter: set OPENROUTER_API_KEY (env or the nearest .env)",
                "  \u{2022} claude-code: install Claude Code, run `claude` once and /login",
                "  \u{2022} local model, e.g. Ollama: { provider: \"openai\", baseUrl: \"http://localhost:11434/v1\", model: \"<model>\" }",
            ]
            .join("\n"),
        ));
    };
    Ok(PlannerConfig { provider, model: None, base_url: None })
}

/// A key counts only when non-empty: the TS checks are truthiness checks, and `""` is falsy.
fn non_empty(key: &Option<String>) -> Option<&str> {
    key.as_deref().filter(|s| !s.is_empty())
}

/// The error for a response that does not have the shape we expect. The body is cut to 500 UTF-16 units,
/// as in the TS, so a huge error page cannot flood the log.
fn unexpected(provider: &str, raw: &Value) -> Error {
    let json = serde_json::to_string(raw).unwrap_or_default();
    Error(format!("unexpected {provider} response: {}", crate::js::take_utf16(&json, 500)))
}
