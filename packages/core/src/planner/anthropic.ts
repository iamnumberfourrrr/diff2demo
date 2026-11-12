// Anthropic Messages API adapter: native tool_use / tool_result blocks.
import { isRecord, postJson } from './http.ts';
import { runToolLoop, type ChatModel, type Msg, type ModelTurn, type ToolCall } from './loop.ts';
import type { Planner, PlannerConfig } from './types.ts';

const DEFAULT_MODEL = 'claude-sonnet-5-5';
const DEFAULT_BASE_URL = 'https://api.anthropic.com';
const MAX_TOKENS = 8000;

type Block =
  | { type: 'text'; text: string }
  | { type: 'tool_use'; id: string; name: string; input: Record<string, unknown> }
  | { type: 'tool_result'; tool_use_id: string; content: string; is_error: boolean };

interface WireMessage {
  role: 'user' | 'assistant';
  content: Block[];
}

function toWire(messages: Msg[]): WireMessage[] {
  return messages.map((m): WireMessage => {
    if (m.role === 'user') return { role: 'user', content: [{ type: 'text', text: m.text }] };
    if (m.role === 'assistant') {
      const content: Block[] = [];
      if (m.text) content.push({ type: 'text', text: m.text });
      for (const c of m.toolCalls) content.push({ type: 'tool_use', id: c.id, name: c.name, input: c.args });
      return { role: 'assistant', content };
    }
    return {
      role: 'user',
      content: m.results.map((r) => ({ type: 'tool_result', tool_use_id: r.id, content: r.content, is_error: r.isError })),
    };
  });
}

function parseTurn(raw: unknown): ModelTurn {
  if (!isRecord(raw) || !Array.isArray(raw.content)) {
    throw new Error(`unexpected Anthropic response: ${JSON.stringify(raw).slice(0, 500)}`);
  }
  let text = '';
  const toolCalls: ToolCall[] = [];
  for (const b of raw.content) {
    if (!isRecord(b)) continue;
    if (b.type === 'text' && typeof b.text === 'string') text += b.text;
    else if (b.type === 'tool_use' && typeof b.id === 'string' && typeof b.name === 'string') {
      toolCalls.push({ id: b.id, name: b.name, args: isRecord(b.input) ? b.input : {} });
    }
  }
  return { text, toolCalls };
}

export function createAnthropicPlanner(cfg: PlannerConfig, apiKey: string): Planner {
  const base = (cfg.baseUrl ?? DEFAULT_BASE_URL).replace(/\/+$/, '');
  const model = cfg.model ?? DEFAULT_MODEL;
  const chat: ChatModel = {
    async turn(system, messages, tools) {
      const raw = await postJson(
        `${base}/v1/messages`,
        { 'x-api-key': apiKey, 'anthropic-version': '2023-06-01' },
        {
          model,
          max_tokens: MAX_TOKENS,
          system,
          messages: toWire(messages),
          tools: tools.map((t) => ({ name: t.name, description: t.description, input_schema: t.parameters })),
        },
      );
      return parseTurn(raw);
    },
  };
  return {
    id: 'anthropic',
    run: (req) => runToolLoop(chat, req),
  };
}
