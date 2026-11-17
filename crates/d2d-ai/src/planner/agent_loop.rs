//! Provider-neutral tool loop. The model proposes tool calls; we run them over the worktree and feed the
//! results back, until the model answers with plain text.

use d2d_types::util::Cancel;
use d2d_types::{Error, Result};
use serde_json::Map;
use serde_json::Value;

use super::PlannerRequest;
use super::tools::{self, ToolSpec};

/// The model may take this many tool round trips before the loop gives up. Bounds cost and runaway loops.
const MAX_TURNS: usize = 40;

/// One tool call proposed by the model. `args` is always an object; when the provider sent something
/// unparseable, `args` is empty and `args_error` says why, so the model gets the reason back as a tool error.
#[derive(Clone, Debug)]
pub(crate) struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Map<String, Value>,
    pub args_error: Option<String>,
}

/// One model reply: its text and any tool calls it made.
#[derive(Clone, Debug, Default)]
pub(crate) struct ModelTurn {
    pub text: String,
    pub calls: Vec<ToolCall>,
}

#[derive(Clone, Debug)]
pub(crate) struct ToolResult {
    pub call_id: String,
    pub content: String,
    pub is_error: bool,
}

/// The conversation so far, in provider-neutral form. Provider adapters translate it to their wire format.
#[derive(Clone, Debug)]
pub(crate) enum Msg {
    User(String),
    Assistant(ModelTurn),
    Tool(Vec<ToolResult>),
}

/// One request/response round trip with a chat-style model. Provider adapters implement this.
pub(crate) trait ChatModel {
    fn turn(&self, system: &str, messages: &[Msg], tools: &[ToolSpec], cancel: &Cancel) -> Result<ModelTurn>;
}

/// Drive `model` until it stops calling tools, and return its final text (trimmed, as the TS does).
pub(crate) fn run_tool_loop(model: &dyn ChatModel, req: &PlannerRequest<'_>) -> Result<String> {
    let specs = tools::tool_specs();
    let mut messages = vec![Msg::User(req.prompt.to_string())];
    for _ in 0..MAX_TURNS {
        req.cancel.check()?;
        let turn = model.turn(req.system, &messages, &specs, req.cancel)?;
        if turn.calls.is_empty() {
            return Ok(turn.text.trim().to_string());
        }

        let mut results = Vec::with_capacity(turn.calls.len());
        for call in &turn.calls {
            (req.log)(&format!("  {}", tools::describe_call(&call.name, &call.args)));
            if let Some(err) = &call.args_error {
                results.push(ToolResult {
                    call_id: call.id.clone(),
                    content: format!("error: {err}"),
                    is_error: true,
                });
                continue;
            }
            let out = tools::run_tool(req.cwd, &call.name, &call.args);
            results.push(ToolResult {
                call_id: call.id.clone(),
                content: out.content,
                is_error: out.is_error,
            });
        }
        messages.push(Msg::Assistant(turn));
        messages.push(Msg::Tool(results));
    }
    Err(Error(format!("planner did not finish within {MAX_TURNS} tool-loop turns")))
}
