// OpenAI-compatible Chat Completions adapter (OpenAI, Ollama, LM Studio, vLLM, …) with function calling.
import { isRecord, postJson } from './http.ts';
import { runToolLoop, type ChatModel, type Msg, type ModelTurn, type ToolCall } from './loop.ts';
import type { Planner, PlannerConfig } from './types.ts';

const DEFAULT_MODEL = 'gpt-6-astra';
const DEFAULT_BASE_URL = 'https://api.openai.com/v1';
const OPENROUTER_MODEL = 'meta/muse-spark-1.3-contributor';
const OPENROUTER_BASE_URL = 'https://openrouter.ai/api/v1';

interface WireToolCall {
  id: string;
  type: 'function';
  function: { name: string; arguments: string };
}

type WireMessage =
  | { role: 'system' | 'user'; content: string }
  | { role: 'assistant'; content: string | null; tool_calls?: WireToolCall[] }
  | { role: 'tool'; tool_call_id: string; content: string };

function toWire(system: string, messages: Msg[]): WireMessage[] {
  const out: WireMessage[] = [{ role: 'system', content: system }];
  for (const m of messages) {
    if (m.role === 'user') out.push({ role: 'user', content: m.text });
    else if (m.role === 'assistant') {
      out.push({
        role: 'assistant',
        content: m.text || null,
        tool_calls: m.toolCalls.length > 0
          ? m.toolCalls.map((c) => ({ id: c.id, type: 'function', function: { name: c.name, arguments: JSON.stringify(c.args) } }))
          : undefined,
      });
    } else {
      for (const r of m.results) out.push({ role: 'tool', tool_call_id: r.id, content: r.content });
    }
  }
  return out;
}

function toolCall(id: string, name: string, rawArgs: unknown): ToolCall {
  let args: unknown = rawArgs;
  if (typeof rawArgs === 'string') {
    try {
      args = rawArgs.trim() === '' ? {} : JSON.parse(rawArgs);
    } catch {
      return { id, name, args: {}, argsError: `arguments are not valid JSON: ${rawArgs.slice(0, 200)}` };
    }
  }
  if (!isRecord(args)) return { id, name, args: {}, argsError: 'arguments must be a JSON object' };
  return { id, name, args };
}

function parseTurn(raw: unknown): ModelTurn {
  const choice = isRecord(raw) && Array.isArray(raw.choices) ? raw.choices[0] : undefined;
  if (!isRecord(choice) || !isRecord(choice.message)) {
    throw new Error(`unexpected OpenAI response: ${JSON.stringify(raw).slice(0, 500)}`);
  }
  const msg = choice.message;
  const text = typeof msg.content === 'string' ? msg.content : '';
  const toolCalls: ToolCall[] = [];
  if (Array.isArray(msg.tool_calls)) {
    for (const tc of msg.tool_calls) {
      if (!isRecord(tc) || !isRecord(tc.function) || typeof tc.function.name !== 'string') continue;
      const id = typeof tc.id === 'string' ? tc.id : `call_${toolCalls.length}`;
      toolCalls.push(toolCall(id, tc.function.name, tc.function.arguments));
    }
  }
  return { text, toolCalls };
}

export function createOpenAIPlanner(cfg: PlannerConfig, apiKey: string | undefined): Planner {
  const viaOpenRouter = cfg.provider === 'openrouter';
  if (cfg.baseUrl && !cfg.model) {
    throw new Error(`${viaOpenRouter ? 'openrouter' : 'openai'} planner: "model" is required when baseUrl is set (e.g. "llama3.1" for Ollama)`);
  }
  if (!cfg.baseUrl && !apiKey) {
    throw new Error(viaOpenRouter
      ? 'openrouter planner needs OPENROUTER_API_KEY (or "openrouter" in keys.json)'
      : 'openai planner needs OPENAI_API_KEY (or "openai" in keys.json)');
  }
  const base = (cfg.baseUrl ?? (viaOpenRouter ? OPENROUTER_BASE_URL : DEFAULT_BASE_URL)).replace(/\/+$/, '');
  const model = cfg.model ?? (viaOpenRouter ? OPENROUTER_MODEL : DEFAULT_MODEL);
  const headers: Record<string, string> = {};
  if (apiKey) headers.authorization = `Bearer ${apiKey}`;

  const chat: ChatModel = {
    async turn(system, messages, tools) {
      const raw = await postJson(`${base}/chat/completions`, headers, {
        model,
        messages: toWire(system, messages),
        tools: tools.map((t) => ({
          type: 'function',
          function: { name: t.name, description: t.description, parameters: t.parameters },
        })),
      });
      return parseTurn(raw);
    },
  };
  return {
    id: viaOpenRouter ? 'openrouter' : 'openai',
    run: (req) => runToolLoop(chat, req),
  };
}
