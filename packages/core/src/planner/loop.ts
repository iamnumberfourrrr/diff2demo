// Provider-neutral tool loop: the model proposes tool calls, we run them over the worktree and feed results back.
import type { PlannerRequest } from './types.ts';
import { TOOL_SPECS, describeCall, runTool, type ToolSpec } from './tools.ts';

export interface ToolCall {
  id: string;
  name: string;
  args: Record<string, unknown>;
  /** Set when the model's arguments could not be parsed; the call is reported as a tool error. */
  argsError?: string;
}

export interface ModelTurn {
  text: string;
  toolCalls: ToolCall[];
}

export interface ToolResult {
  id: string;
  name: string;
  content: string;
  isError: boolean;
}

export type Msg =
  | { role: 'user'; text: string }
  | { role: 'assistant'; text: string; toolCalls: ToolCall[] }
  | { role: 'tool'; results: ToolResult[] };

/** One request/response round trip with a chat-style model. Provider adapters implement this. */
export interface ChatModel {
  turn(system: string, messages: Msg[], tools: ToolSpec[]): Promise<ModelTurn>;
}

const MAX_TURNS = 40;

export async function runToolLoop(model: ChatModel, req: PlannerRequest): Promise<string> {
  const messages: Msg[] = [{ role: 'user', text: req.prompt }];
  for (let turn = 0; turn < MAX_TURNS; turn++) {
    const res = await model.turn(req.system, messages, TOOL_SPECS);
    messages.push({ role: 'assistant', text: res.text, toolCalls: res.toolCalls });
    if (res.toolCalls.length === 0) return res.text.trim();

    const results: ToolResult[] = [];
    for (const call of res.toolCalls) {
      req.log?.(`  ${describeCall(call.name, call.args)}`);
      if (call.argsError !== undefined) {
        results.push({ id: call.id, name: call.name, content: `error: ${call.argsError}`, isError: true });
        continue;
      }
      const out = await runTool(req.cwd, call.name, call.args);
      results.push({ id: call.id, name: call.name, content: out.content, isError: out.isError });
    }
    messages.push({ role: 'tool', results });
  }
  throw new Error(`planner did not finish within ${MAX_TURNS} tool-loop turns`);
}
