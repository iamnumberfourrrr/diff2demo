# diff2demo

Turn a Change into a narrated Demo: a screen-recorded walkthrough of a new UI feature, with voice, captions, chapters, a short Preview, and a written Guide.

```mermaid
flowchart LR
  C[Change: git range] --> P[Planner] --> Plan
  Plan --> R{Rehearsal}
  R -- failed Action --> F[Fingerprint match] --> R
  R -- still failing --> Rep[Repair by the planner] --> R
  R -- passed --> V[Narration] --> Rec[Recording] --> D[Demo · SRT · Preview · Guide]
```

Vocabulary: [GLOSSARY.md](GLOSSARY.md). Direction: [docs/ROADMAP.md](docs/ROADMAP.md). Decisions: [docs/adr](docs/adr).

## Install

Node ≥ 22.18 (runs the TypeScript sources directly). macOS or Linux.

```bash
npm install
npx playwright install chromium
npm run build -w packages/studio   # the Studio's web UI
npm link -w packages/cli        # puts `diff2demo` on your PATH
```

## Use

```bash
cd ~/code/my-app
diff2demo init                                  # detects start command, URL, UI paths → diff2demo.config.json (commit it)
diff2demo --range main...HEAD --out demos/export.mp4
```

The default command is `render`:

1. Plans from the Change.
2. Starts the Target App, or reuses one already answering at `url`.
3. Rehearses, with Fingerprint matching and Repair.
4. Narrates, records, and writes the outputs.

| Command | |
|---|---|
| `diff2demo plan --range …` | write `<out>.plan.json` only |
| `diff2demo rehearse --plan f.plan.json` | Rehearse (and Repair) only |
| `diff2demo render --plan f.plan.json` | render an existing Plan; no planning |
| `diff2demo auth login <profile>` | sign in once in a visible browser; reuse with `--profile <profile>` |

Typical loop: `plan`, edit the JSON, `render --plan`.

### Outputs (next to `--out`)

| File | |
|---|---|
| `x.mp4` | the Demo: video, narration, one chapter per Step |
| `x.srt` | captions |
| `x.preview.gif` | Preview: the opening moments of every Step, ≤ 12 s, plays inline in a PR |
| `x.guide.md` + `x.guide/` | Guide: one screenshot per Step, Narration as text |
| `x.report.md` | Rehearsal report: per-Step results, Fingerprint fixes, Repairs |
| `x.plan.json` | the Plan, updated with Fingerprints and Repairs |

If any Step still fails after Repair, nothing is filmed and the command exits with code 3 ([ADR 0005](docs/adr/0005-rehearsal-gates-recording.md)).

## Studio

```bash
cd ~/code/my-app && diff2demo studio      # or: diff2demo studio ~/code/app-a ~/code/app-b [--port 4545] [--no-open]
```

A local web UI at `http://127.0.0.1:4545/`, served by the same CLI. It binds to this machine only and has no account or cloud.

- **Projects:** register repositories, edit their config (or *Detect* it), pick a Change, and plan a Demo from it. Optionally give the planner a Hint.
- **Demo workspace:** the Plan as a storyboard, one frame per Step with its Guide shot and Narration.
  - Edit Narration, Actions, Steps and Setup; every edit autosaves and is validated.
  - **Pick element**: the Studio drives the Target App, unfilmed, to just before that Action. Click the element on the live frame to set its selector and Fingerprint.
  - Preview each Step's voice.
- **Rehearse:** runs live with per-Step marks. A failing Step stops the run with a proposed **Repair** to accept or reject; nothing is applied without you.
- **Render** films the Demo after a passing Rehearsal.
- **Re-record this Step** films only that Step again and splices it in; the other Steps stay frame for frame. It applies when only that Step changed since the Recording. Rewording Narration keeps the Demo rendered, so a reworded Step can be re-recorded alone.
- **Jobs:** planning, Rehearsal, rendering and re-recording run one at a time in a queue you can watch and cancel.
- **Auth Profiles:** sign in once in a visible browser and save the session.

Demos live in your user directory (`~/.config/diff2demo/studio/`, or `$DIFF2DEMO_HOME/studio`), never in the repo.

UI development: run `diff2demo studio --no-open` and `npm run dev -w packages/studio`. Vite on `:5199` proxies `/api` and `/media` to `:4545`.

## Config: `diff2demo.config.json`

```json
{
  "url": "http://localhost:5173",
  "start": "pnpm run dev",
  "uiPaths": ["src/**", "public/**"],
  "stages": { "mcp-widget": "/stages/mcp-widget.html" },
  "viewport": { "width": 1280, "height": 720 },
  "browser": { "source": "launch" },
  "authProfile": "demo-user",
  "voice": { "provider": "kokoro", "voice": "af_heart", "speed": 1 },
  "planner": { "provider": "anthropic", "model": "claude-sonnet-5-5" },
  "repairAttempts": 2,
  "outWidth": 1920
}
```

Only `url` is required. Every key has a CLI flag (`--help`).

- **`uiPaths`**: git pathspec globs whose changes count as UI, e.g. `app/views/**` (Rails) or `**/templates/**` (Django). Leave it empty to use the whole Change.
- **`browser.source`**:
  - `launch` (default): a clean headless Chromium.
  - `attach`: a background tab in a running Chrome, using that browser's signed-in session. Only diff2demo's own tab is touched, and ending the session disconnects without closing the browser.
    - **Your own Chrome** (`endpoint` empty or `"auto"`, the default): in Chrome 144 or later, open `chrome://inspect/#remote-debugging` and turn remote debugging on. diff2demo finds the address Chrome writes, `DevToolsActivePort` in your Chrome profile folder, and Chrome asks you to **Allow** each connection; a Rehearsal and a Recording are two connections.
    - **A separate debugging Chrome** (`endpoint: "http://127.0.0.1:9222"`), when you'd rather not be prompted. Since Chrome 136 this needs its own profile; sign in to your app there once:

      ```bash
      "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
        --remote-debugging-port=9222 --user-data-dir="$HOME/.config/diff2demo/chrome"   # Linux: google-chrome …
      ```

    The omp browser-relay (`:9224`) can't be used: Playwright can neither open nor see tabs through it, and diff2demo stops with this advice.
  - `remote`: a browser service, with `endpoint` set to a Playwright `ws://` endpoint or a CDP `http://` endpoint.
- **`voice.provider`**: `kokoro` (default) is local and offline after a one-time ~90 MB model download. Also `say` (macOS), `openai`, and `elevenlabs`.
- **`planner.provider`**: `anthropic`, `openai`, or `claude-code` (the `claude` CLI). For Ollama or any other OpenAI-compatible server, use `{ "provider": "openai", "baseUrl": "http://localhost:11434/v1", "model": "…" }`. If omitted, the first available of an Anthropic key, an OpenAI key, or `claude` on PATH is used.

Keys never go in the repo. Set `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, or `ELEVENLABS_API_KEY`, or put them in `~/.config/diff2demo/keys.json`. Auth Profiles and voice models live in the same directory (`$DIFF2DEMO_HOME` overrides it).

## Plan v2

```json
{
  "version": 2,
  "title": "Search and status filters",
  "startPath": "/",
  "setup": [],
  "steps": [
    { "narration": "Every view can also go fullscreen.",
      "actions": [
        { "action": "click", "selector": "#widget >>> #fs" },
        { "action": "wait", "until": "narration" },
        { "action": "click", "selector": "#widget >>> #fs" }
      ] }
  ]
}
```

A Step is one Narration line plus the Actions performed while it is spoken. It lasts as long as the longer of the two.

`setup` runs before filming and is never shown. Actions:

| Action | Fields |
|---|---|
| `goto` | `path` |
| `click`, `hover`, `highlight` | `selector` |
| `fill`, `select` | `selector`, `value` |
| `press` | `key`, optional `selector` |
| `scroll` | optional `selector`, `by` |
| `drag` | `selector`, `to` |
| `wait` | `seconds`, or `until: "narration"` |

Any element Action also takes `at: [fx, fy]` (the point within the element) and `waitFor` (a selector that must appear afterwards).

Selectors are CSS, `text=…`, `role=button[name="Export"]`, or any Playwright selector. `frame >>> inner` enters an iframe.

Rehearsal stores a `fingerprint` on each element Action. When a selector stops matching, the Fingerprint finds the element again before the planner is asked.

Examples:

- `examples/tasks-search.plan.json`: for `../sample-app`.
- `examples/mcp-widget-stage.plan.json`: an MCP App widget on its Stage, `../mcp-host`.

## Development

```bash
npm run typecheck
npm test
```

Workspace: `packages/core` holds the engine, planner, voice, and outputs; `packages/cli` holds the command line. The Plan v2 types in `packages/core/src/plan/types.ts` are the contract every package consumes.
