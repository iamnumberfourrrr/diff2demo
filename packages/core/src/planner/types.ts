export type PlannerProviderId = 'anthropic' | 'openai' | 'openrouter' | 'claude-code';

export interface PlannerConfig {
  provider: PlannerProviderId;
  model?: string;
  /** openai: any OpenAI-compatible endpoint, e.g. http://localhost:11434/v1 for Ollama. anthropic: API base override. openrouter: OpenRouter endpoint override. */
  baseUrl?: string;
}

export interface PlannerRequest {
  system: string;
  prompt: string;
  /** Root of the worktree the planner may read. Tools never leave it. */
  cwd: string;
  log?: (line: string) => void;
}

/**
 * An agent that may read the worktree (read / search / list) before answering.
 * Returns the model's final text answer.
 */
export interface Planner {
  readonly id: PlannerProviderId;
  run(req: PlannerRequest): Promise<string>;
}
