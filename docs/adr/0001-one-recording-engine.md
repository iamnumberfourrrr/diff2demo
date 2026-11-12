# One recording engine; the browser source is pluggable

Today two recorders exist (`record.js` launches Playwright, `record-cdp.js` drives a relay over raw CDP), and they accept different Actions: `drag`, `at`/`toAt`, and `>>>` frame piercing only work over CDP, so a Plan can silently fail depending on how it is recorded. We keep a single engine that owns the Action vocabulary, element resolution, overlay, and capture, and make only *how the browser is obtained* pluggable: launch a clean browser, attach to the author's running browser, or connect to a remote one. A Plan therefore behaves identically wherever it runs, which is what the "publishable with at most one edit" goal depends on.

## Considered Options

- Keep both engines behind a declared capability table, validating Plans against the chosen engine: rejected because every new Action would be built twice and Plans would stay engine-specific.
