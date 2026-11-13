import { accessSync, constants } from 'node:fs';
import path from 'node:path';
import type { Keys } from '../user.ts';
import { createAnthropicPlanner } from './anthropic.ts';
import { createClaudeCodePlanner } from './claude-code.ts';
import { createOpenAIPlanner } from './openai.ts';
import type { Planner, PlannerConfig } from './types.ts';

export type { Planner, PlannerConfig, PlannerProviderId, PlannerRequest } from './types.ts';

export function createPlanner(cfg: PlannerConfig, keys: Keys): Planner {
  switch (cfg.provider) {
    case 'anthropic':
      if (!keys.anthropic) throw new Error('anthropic planner needs ANTHROPIC_API_KEY (or "anthropic" in keys.json)');
      return createAnthropicPlanner(cfg, keys.anthropic);
    case 'openai':
      return createOpenAIPlanner(cfg, keys.openai);
    case 'openrouter':
      return createOpenAIPlanner(cfg, keys.openrouter);
    case 'claude-code':
      return createClaudeCodePlanner(cfg);
    default:
      throw new Error(`unknown planner provider: ${cfg.provider}`);
  }
}

export function defaultPlannerConfig(keys: Keys): PlannerConfig {
  if (keys.openrouter) return { provider: 'openrouter' };
  if (keys.anthropic) return { provider: 'anthropic' };
  if (keys.openai) return { provider: 'openai' };
  if (onPath('claude')) return { provider: 'claude-code' };
  throw new Error([
    'No planner available. Choose one:',
    '  • anthropic: set ANTHROPIC_API_KEY (or "anthropic" in keys.json)',
    '  • openai: set OPENAI_API_KEY (or "openai" in keys.json)',
    '  • openrouter: set OPENROUTER_API_KEY (or "openrouter" in keys.json)',
    '  • claude-code: install Claude Code, run `claude` once and /login',
    '  • local model, e.g. Ollama: { provider: "openai", baseUrl: "http://localhost:11434/v1", model: "<model>" }',
  ].join('\n'));
}

function onPath(bin: string): boolean {
  const exts = process.platform === 'win32' ? ['', '.exe', '.cmd', '.bat'] : [''];
  for (const dir of (process.env.PATH ?? '').split(path.delimiter)) {
    if (!dir) continue;
    for (const ext of exts) {
      try {
        accessSync(path.join(dir, bin + ext), constants.X_OK);
        return true;
      } catch {
        // not here; keep looking
      }
    }
  }
  return false;
}
