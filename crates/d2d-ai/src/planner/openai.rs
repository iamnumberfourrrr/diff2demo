//! OpenAI-compatible Chat Completions adapter (OpenAI, OpenRouter, Ollama,
//! LM Studio, vLLM, ...) with function calling.

use d2d_types::config::{PlannerConfig, PlannerProviderId};
use d2d_types::util::Cancel;
use d2d_types::{Error, Result};
use serde_json::{Map, Value, json};

use super::agent_loop::{ChatModel, ModelTurn, Msg, ToolCall, run_tool_loop};
use super::http::post_json;
use super::tools::ToolSpec;
use super::{Planner, PlannerRequest, non_empty};

pub(crate) const DEFAULT_MODEL: &str = "gpt-6-astra";
const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
pub(crate) const OPENROUTER_MODEL: &str = "meta/muse-spark-1.3-contributor";
const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";

pub(crate) struct OpenAi {
    id: PlannerProviderId,
    endpoint: String,
    headers: Vec<(String, String)>,
    model: String,
}

/// Builds the planner for OpenAI or OpenRouter. A custom `baseUrl` (a local
/// server) may run without a key, but then it needs an explicit model because
/// the built-in default would not exist there.
pub(crate) fn create(cfg: &PlannerConfig, api_key: Option<&str>) -> Result<Box<dyn Planner>> {
    let via_openrouter = cfg.provider == PlannerProviderId::Openrouter;
    let base_url = non_empty(&cfg.base_url);
    let model_cfg = non_empty(&cfg.model);
    let api_key = api_key.filter(|s| !s.is_empty());
    let provider_name = if via_openrouter { "openrouter" } else { "openai" };
    if base_url.is_some() && model_cfg.is_none() {
        return Err(Error(format!(
            "{provider_name} planner: \"model\" is required when baseUrl is set (e.g. \"llama3.1\" for Ollama)"
        )));
    }
    if base_url.is_none() && api_key.is_none() {
        return Err(Error(if via_openrouter {
            "openrouter planner needs OPENROUTER_API_KEY (env or the nearest .env)".to_string()
        } else {
            "openai planner needs OPENAI_API_KEY (env or the nearest .env)".to_string()
        }));
    }
    let default_base = if via_openrouter {
        OPENROUTER_BASE_URL
    } else {
        DEFAULT_BASE_URL
    };
    let base = cfg
        .base_url
        .as_deref()
        .unwrap_or(default_base)
        .trim_end_matches('/');
    let model = match &cfg.model {
        Some(m) => m.clone(),
        None if via_openrouter => OPENROUTER_MODEL.to_string(),
        None => DEFAULT_MODEL.to_string(),
    };
    let mut headers = Vec::new();
    if let Some(key) = api_key {
        headers.push(("authorization".to_string(), format!("Bearer {key}")));
    }
    Ok(Box::new(OpenAi {
        id: if via_openrouter {
            PlannerProviderId::Openrouter
        } else {
            PlannerProviderId::Openai
        },
        endpoint: format!("{base}/chat/completions"),
        headers,
        model,
    }))
}

impl Planner for OpenAi {
    fn id(&self) -> PlannerProviderId {
        self.id
    }

    fn run(&self, req: &PlannerRequest<'_>) -> Result<String> {
        run_tool_loop(self, req)
    }
}

impl ChatModel for OpenAi {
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
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    },
                })
            })
            .collect();
        let body = json!({
            "model": self.model,
            "messages": to_wire(system, messages),
            "tools": wire_tools,
        });
        let raw = post_json(&self.endpoint, &self.headers, &body, cancel)?;
        parse_turn(&raw)
    }
}

/// The system prompt leads the transcript. An assistant turn with no text
/// sends `content: null`, and tool calls are re-serialised as JSON strings,
/// which is what Chat Completions expects.
fn to_wire(system: &str, messages: &[Msg]) -> Vec<Value> {
    let mut out = vec![json!({ "role": "system", "content": system })];
    for m in messages {
        match m {
            Msg::User(text) => out.push(json!({ "role": "user", "content": text })),
            Msg::Assistant(turn) => {
                let content = if turn.text.is_empty() {
                    Value::Null
                } else {
                    Value::String(turn.text.clone())
                };
                let mut msg = json!({ "role": "assistant", "content": content });
                if !turn.calls.is_empty() {
                    let calls: Vec<Value> = turn.calls.iter().map(wire_tool_call).collect();
                    msg["tool_calls"] = Value::Array(calls);
                }
                out.push(msg);
            }
            Msg::Tool(results) => {
                for r in results {
                    out.push(json!({
                        "role": "tool",
                        "tool_call_id": r.call_id,
                        "content": r.content,
                    }));
                }
            }
        }
    }
    out
}

fn wire_tool_call(c: &ToolCall) -> Value {
    json!({
        "id": c.id,
        "type": "function",
        "function": {
            "name": c.name,
            "arguments": Value::Object(c.args.clone()).to_string(),
        },
    })
}

/// Turns a provider tool call into a neutral `ToolCall`. Arguments usually
/// arrive as a JSON string; a malformed or non-object payload becomes an
/// `args_error` so the model sees the problem as a tool error rather than
/// the whole run failing.
fn tool_call(id: String, name: String, raw: Option<&Value>) -> ToolCall {
    let parsed: Result<Value, String> = match raw {
        Some(Value::String(s)) => {
            if s.trim().is_empty() {
                Ok(Value::Object(Map::new()))
            } else {
                serde_json::from_str::<Value>(s).map_err(|_| {
                    format!(
                        "arguments are not valid JSON: {}",
                        crate::js::take_utf16(s, 200)
                    )
                })
            }
        }
        Some(v) => Ok(v.clone()),
        None => Ok(Value::Null),
    };
    match parsed {
        Ok(Value::Object(args)) => ToolCall {
            id,
            name,
            args,
            args_error: None,
        },
        Ok(_) => rejected(id, name, "arguments must be a JSON object".to_string()),
        Err(msg) => rejected(id, name, msg),
    }
}

fn rejected(id: String, name: String, msg: String) -> ToolCall {
    ToolCall {
        id,
        name,
        args: Map::new(),
        args_error: Some(msg),
    }
}

/// Reads the first choice's message. Tool calls without a string name or an
/// object `function` are skipped, and a missing call id is synthesised from
/// its position so every result can still be matched back.
fn parse_turn(raw: &Value) -> Result<ModelTurn> {
    let message = raw
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("message"))
        .and_then(Value::as_object);
    let Some(msg) = message else {
        return Err(super::unexpected("OpenAI", raw));
    };
    let text = msg
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut calls = Vec::new();
    if let Some(tool_calls) = msg.get("tool_calls").and_then(Value::as_array) {
        for tc in tool_calls {
            let Some(func) = tc.get("function").and_then(Value::as_object) else {
                continue;
            };
            let Some(name) = func.get("name").and_then(Value::as_str) else {
                continue;
            };
            let id = match tc.get("id").and_then(Value::as_str) {
                Some(id) => id.to_string(),
                None => format!("call_{}", calls.len()),
            };
            calls.push(tool_call(id, name.to_string(), func.get("arguments")));
        }
    }
    Ok(ModelTurn { text, calls })
}
