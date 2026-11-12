# The Target App always runs from a local checkout

Every Demo is planned and recorded against code on disk: a pull/merge request URL is resolved by fetching its branch into a temporary worktree, the planner reads only that worktree, and the configured start command runs there. We deliberately ignore preview deployments (Vercel, Netlify, Render) and do not build API-backed repository reading, so there is exactly one way a Target App comes to exist and the code the planner reads is always the code being filmed.

## Consequences

- PR-URL input requires a local clone of the repository and whatever the start command needs (dependencies, databases, env).
- When an automated runner is added later, it must never execute code from fork pull requests.
