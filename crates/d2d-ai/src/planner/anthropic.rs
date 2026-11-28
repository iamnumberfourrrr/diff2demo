//! Anthropic Messages API adapter: native `tool_use` / `tool_result` blocks.

use d2d_types::config::{PlannerConfig, PlannerProviderId};
use d2d_types::util::Cancel;
use d2d_types::Result;
use serde_json::{Map, Value, json};

use super::agent_loop::{ChatModel, ModelTurn, Msg, ToolCall, run_tool_loop};
use super::http::post_json;
use super::tools::ToolSpec;
use super::{Planner, PlannerRequest};

pub(crate) const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const MAX_TOKENS: u64 = 8000;
const API_VERSION: &str = "2023-06-01";

pub(crate) struct Anthropic {
    url: String,
    api_key: String,
    model: String,
}

/// Builds the planner. The base URL keeps an explicitly empty string (as the
/// TS `??` does) and only trailing slashes are trimmed, so the endpoint is
/// always `<base>/v1/messages`.
pub(crate) fn create(cfg: &PlannerConfig, api_key: &str) -> Box<dyn Planner> {
    let base = cfg
        .base_url
        .as_deref()
        .unwrap_or(DEFAULT_BASE_URL)
        .trim_end_matches('/');
    Box::new(Anthropic {
        url: format!("{base}/v1/messages"),
        api_key: api_key.to_string(),
        model: cfg
            .model
            .clone()
            .unwrap_or_else(|| DEFAULT_MODEL.to_string()),
    })
}

impl Planner for Anthropic {
    fn id(&self) -> PlannerProviderId {
        PlannerProviderId::Anthropic
    }

    fn run(&self, req: &PlannerRequest<'_>) -> Result<String> {
        run_tool_loop(self, req)
    }
}

impl ChatModel for Anthropic {
    fn turn(
        &self,
        system: &str,
        messages: &[Msg],
        tools: &[ToolSpec],
        cancel: &Cancel,
    ) -> Result<ModelTurn> {
        let wire_tools: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.parameters,
                })
            })
            .collect();
        let body = json!({
            "model": self.model,
            "max_tokens": MAX_TOKENS,
            "system": system,
            "messages": to_wire(messages),
            "tools": wire_tools,
        });
        let headers = [
            ("x-api-key".to_string(), self.api_key.clone()),
            ("anthropic-version".to_string(), API_VERSION.to_string()),
        ];
        let raw = post_json(&self.url, &headers, &body, cancel)?;
        parse_turn(&raw)
    }
}

/// Maps the neutral transcript onto Anthropic content blocks. Tool results
/// travel back as a user turn, which is how the Messages API expects them.
fn to_wire(messages: &[Msg]) -> Vec<Value> {
    messages
        .iter()
        .map(|m| match m {
            Msg::User(text) => json!({
                "role": "user",
                "content": [{ "type": "text", "text": text }],
            }),
            Msg::Assistant(turn) => {
                let mut content: Vec<Value> = Vec::new();
                if !turn.text.is_empty() {
                    content.push(json!({ "type": "text", "text": turn.text }));
                }
                for c in &turn.calls {
                    content.push(json!({
                        "type": "tool_use",
                        "id": c.id,
                        "name": c.name,
                        "input": c.args,
                    }));
                }
                json!({ "role": "assistant", "content": content })
            }
            Msg::Tool(results) => {
                let content: Vec<Value> = results
                    .iter()
                    .map(|r| {
                        json!({
                            "type": "tool_result",
                            "tool_use_id": r.call_id,
                            "content": r.content,
                            "is_error": r.is_error,
                        })
                    })
                    .collect();
                json!({ "role": "user", "content": content })
            }
        })
        .collect()
}

/// Reads text blocks and well-formed `tool_use` blocks; anything else in the
/// response is ignored. A response without a `content` array is an error,
/// quoted (truncated) so the author can see what the provider sent.
fn parse_turn(raw: &Value) -> Result<ModelTurn> {
    let Some(content) = raw.get("content").and_then(Value::as_array) else {
        return Err(super::unexpected("Anthropic", raw));
    };
    let mut text = String::new();
    let mut calls = Vec::new();
    for block in content {
        let Some(obj) = block.as_object() else {
            continue;
        };
        match obj.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = obj.get("text").and_then(Value::as_str) {
                    text.push_str(t);
                }
            }
            Some("tool_use") => {
                let id = obj.get("id").and_then(Value::as_str);
                let name = obj.get("name").and_then(Value::as_str);
                if let (Some(id), Some(name)) = (id, name) {
                    let args: Map<String, Value> = obj
                        .get("input")
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    calls.push(ToolCall {
                        id: id.to_string(),
                        name: name.to_string(),
                        args,
                        args_error: None,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(ModelTurn { text, calls })
}
