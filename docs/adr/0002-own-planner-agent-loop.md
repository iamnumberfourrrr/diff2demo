# Own planner agent loop instead of shelling out to an agent CLI

Planning originally ran `claude -p` with Read/Grep/Glob (`plan.js`), which ties the tool to one vendor's CLI and its login. We run our own small agent loop with read/search/list tools over the local worktree and make the model provider pluggable (Anthropic, OpenAI-compatible endpoints including local Ollama, and the Claude Code CLI as one provider among them). This keeps the tool vendor-neutral for a future open-source release and lets Repair reuse the same loop with Rehearsal observations as extra context.

## Considered Options

- Adapters over existing agent CLIs (claude, codex, gemini): no loop to maintain, but each CLI has its own permission model, output format, and auth, and Repair would need a separate path.
- A single tool-less API call with the diff packed in: simplest, but the model can no longer verify selectors against source, which directly lowers first-pass quality.
