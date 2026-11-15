# diff2demo

Turn a Change into a narrated Demo: a screen-recorded walkthrough of a new UI feature, with voice, captions, chapters, a short Preview, and a written Guide.

```mermaid
flowchart LR
  C[Change: git range or commits] --> P[Planner] --> Plan --> V[Narration]
  V --> T{Film Step N}
  T -- Setup and Steps before N replayed unfilmed --> T
  T -- failed Action --> F[Fingerprint match or Repair] --> T
  T -- every Action worked --> K[Take]
  K --> J[Join the Takes] --> D[Demo · SRT · Preview · Guide]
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
2. Narrates every Step.
3. Starts the Target App, or reuses one already answering at `url`.
4. Films each Step without a current Take into its own **Take**. The Steps before it are replayed unfilmed; a failing Step is matched by Fingerprint or Repaired, then filmed again.
5. Joins the Takes and writes the outputs.

Takes are kept in `<out>.takes/`. The next `render --plan` films only the Steps that changed; `--retake 2,5` films those Steps again anyway.

| Command | |
|---|---|
| `diff2demo plan --range …` | write `<out>.plan.json` only |
| `diff2demo plan --uncommitted` | plan from the work not yet committed (modified, staged and new files; a repository with no commits works) |
| `diff2demo plan --brief "Sign in and export a report"` | plan from a Brief: the planner reads the Target App's start page as it is now; no Change, no git needed |
| `diff2demo render --plan f.plan.json [--retake 2,5]` | film the Steps without a current Take, then write the Demo; no planning |
| `diff2demo auth login <profile>` | sign in once in a visible browser; reuse with `--profile <profile>` |

Typical loop: `plan`, edit the JSON, `render --plan`, edit a Step, `render --plan` again (only that Step is filmed).

### Outputs (next to `--out`)

| File | |
|---|---|
| `x.mp4` | the Demo: video, narration, one chapter per Step |
| `x.srt` | captions |
| `x.preview.gif` | Preview: the opening moments of every Step, ≤ 12 s, plays inline in a PR |
| `x.guide.md` + `x.guide/` | Guide: one screenshot per Step, Narration as text |
| `x.report.md` | report of the last filming run: Steps filmed, Fingerprint fixes, Repairs, the failure |
| `x.plan.json` | the Plan, updated with Fingerprints and Repairs |
| `x.takes/` | one Take per Step (video + Guide shot), reused by the next render |

If a Step still fails after Repair, it gets no Take, no Demo is written, and the command exits with code 3 ([ADR 0008](docs/adr/0008-steps-filmed-one-take-each.md)). The Takes filmed before it are kept.

## Studio

```bash
cd ~/code/my-app && diff2demo studio      # or: diff2demo studio ~/code/app-a ~/code/app-b [--port 4545] [--no-open]
```

A local web UI at `http://127.0.0.1:4545/`, served by the same CLI. It binds to this machine only and has no account or cloud.

- **Projects:** register repositories, edit their config (or *Detect* it), and plan a Demo from a Change or a Brief. Optionally give the planner a Hint.
  - A Change is one commit or several: tick the commits (shift-click selects a run) and plan one Demo from them all.
  - **Uncommitted changes:** when the project folder has work not yet committed (including new files, or a repository with no commits yet), it is the first row of Changes and plans like a commit.
  - **Plan from a Brief:** say what the Demo should show. The planner opens the Target App's start page as it is now and writes the Steps from what it sees, so a project with no git (a live website) can be planned too.
  - **Blank Demo:** a title only, no Change and no planner. You show it once on the Live Page and the Studio writes the Steps.
  - The branch control on each Project switches branches (local, or a remote one as a new tracking branch), fetches and pulls (fast-forward only). It is disabled while a job runs for that Project. After a switch or pull, the Target App the Studio started is stopped, so the next job starts it from the new code.
  - Project cards collapse to their header.
- **Demo workspace:** the **Live Page** in the middle (or the Storyboard, one frame per Step, behind a toggle) and the **Step pane** on the right ([ADR 0009](docs/adr/0009-live-page-streamed-from-engine-browser.md)).
  - The Live Page is your Target App, opened by the same browser filming uses (a clean browser signed in as the Demo's Auth Profile, your own Chrome tab with `attach`, or a remote browser) and streamed into the Studio. Click, type, scroll, paste and use its address bar as in any browser; signed-in apps that refuse to be framed work too.
  - **Start Point** (first in the Step pane): the start path and who the Demo is signed in as. Sign in on the Live Page, then *Save the sign-in as* an Auth Profile. A new Demo opens here until you press *Start*.
  - **Pick:** hover the Live Page to see what each element is, click one, and choose *Click it*, *Type into it…*, *Choose an option*, *Highlight it*, *Point at it* or *Drag it to…*. The Action is added to the selected Step and done on the Live Page.
  - **Teach:** what you do on the Live Page is written into the selected Step: clicks, what you typed into a field, dropdown choices, Enter/Escape/Tab and shortcuts, and addresses you go to. When the page was still busy after an Action, the next one first waits for its element. *Next Step* starts a new Step.
  - *Replay to Step N* brings the Live Page to just before that Step. If you browsed away from where the Plan leaves the page, Pick and Teach say the Live Page is **off the Plan** and offer to add a *Go to* first or to Replay. (A single-page app that changes without changing its address is not detected.)
  - The Step pane lists the Setup and every Step. A Step's Actions read as plain sentences; selectors and other details sit under *Advanced*, next to *Pick on page* to point an Action at another element. Collapse the pane to a rail of Step numbers.
  - *Draft Narration* (one Step, or every empty one) has the planner write the line from the Step's Actions and the Live Page. A Step cannot be filmed without Narration.
  - A sidebar lists every Project and its Demos. Open several Demos as tabs; closing a tab closes its Live Page, and an unwatched Live Page closes after 10 minutes. Every edit autosaves and is validated. Preview each Step's voice.
- **Film:** each Step is filmed into its own Take, which you can play in its Step. The Live Page pauses while its Demo is being filmed.
  - *Film this Step*, *From here to the end*, or *Film N Steps* (every Step without a current Take). The Steps before are replayed unfilmed, with live per-Step marks.
  - A failing Step is never filmed. It stops the run with a proposed **Repair** to accept or reject; nothing is applied without you.
  - Editing a Step or its Narration marks its Take *Changed*. Editing an earlier Step only notes that the Take may not follow on smoothly.
- **Render** joins the Takes with their Narration once every Step has a current one. Nothing is filmed again.
- **Jobs:** planning, filming, rendering and voice work run one at a time in a queue you can watch and cancel.
- **Auth Profiles:** sign in once and save the session, on the Live Page or in a visible browser from the Projects screen.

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
  "planner": { "provider": "openrouter", "model": "meta/muse-spark-1.3-contributor" },
  "repairAttempts": 2,
  "outWidth": 1920
}
```

Only `url` is required. Every key has a CLI flag (`--help`).

- **`uiPaths`**: git pathspec globs whose changes count as UI, e.g. `app/views/**` (Rails) or `**/templates/**` (Django). Leave it empty to use the whole Change.
- **`browser.source`**:
  - `launch` (default): a clean headless Chromium.
  - `attach`: a background tab in a running Chrome, using that browser's signed-in session. Only diff2demo's own tab is touched, and ending the session disconnects without closing the browser.
    - **Your own Chrome** (`endpoint` empty or `"auto"`, the default): in Chrome 144 or later, open `chrome://inspect/#remote-debugging` and turn remote debugging on. diff2demo finds the address Chrome writes, `DevToolsActivePort` in your Chrome profile folder, and Chrome asks you to **Allow** each connection; every filming run is one connection.
    - **A separate debugging Chrome** (`endpoint: "http://127.0.0.1:9222"`), when you'd rather not be prompted. Since Chrome 136 this needs its own profile; sign in to your app there once:

      ```bash
      "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
        --remote-debugging-port=9222 --user-data-dir="$HOME/.config/diff2demo/chrome"   # Linux: google-chrome …
      ```

    The omp browser-relay (`:9224`) can't be used: Playwright can neither open nor see tabs through it, and diff2demo stops with this advice.
  - `remote`: a browser service, with `endpoint` set to a Playwright `ws://` endpoint or a CDP `http://` endpoint.
- **`voice.provider`**: `kokoro` (default) is local and offline after a one-time ~90 MB model download. Also `say` (macOS), `openai`, and `elevenlabs`.
- **`planner.provider`**: `openrouter` (default, model `meta/muse-spark-1.3-contributor`), `anthropic`, `openai`, or `claude-code` (the `claude` CLI). For Ollama or any other OpenAI-compatible server, use `{ "provider": "openai", "baseUrl": "http://localhost:11434/v1", "model": "…" }`. If omitted, the first available of an Anthropic key, an OpenAI key, an OpenRouter key, or `claude` on PATH is used.

Keys never go in the repo. Set `OPENROUTER_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, or `ELEVENLABS_API_KEY` in the environment or in a `.env` file (diff2demo reads the nearest `.env` walking up from the working directory). Auth Profiles and voice models live in `~/.config/diff2demo` (`$DIFF2DEMO_HOME` overrides it). `.env` files are git-ignored.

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
| `wait` | `seconds`, or `until: "narration"`; `cut: true` leaves the seconds out of the video |
| `waitUntil` | `until`: `visible` / `hidden` (`value`: selector), `text` (`value`: text on the page), `url` (`value`: part of the URL), `network-idle`; optional `timeout` (s, default 30), `cut` |

Any element Action also takes `at: [fx, fy]` (the point within the element) and `waitFor` (a selector that must appear afterwards).

A **cut** wait keeps the Target App working while filming pauses: the viewer sees the page jump straight to the result. Use it for slow searches, reports and uploads, e.g. `{ "action": "waitUntil", "until": "text", "value": "Report ready", "cut": true }`. The Narration keeps playing over the frames after the cut.

Selectors are CSS, `text=…`, `role=button[name="Export"]`, or any Playwright selector. `frame >>> inner` enters an iframe.

Filming stores a `fingerprint` on each element Action. When a selector stops matching, the Fingerprint finds the element again before the planner is asked.

Examples:

- `examples/tasks-search.plan.json`: for `../sample-app`.
- `examples/mcp-widget-stage.plan.json`: an MCP App widget on its Stage, `../mcp-host`.
- `examples/demo-app/`: Acme Tasks, a signed-in Target App with no dependencies for trying the Live Page (`diff2demo studio examples/demo-app`); its README lists what to try on each page.
- `examples/live-site/`: a public website as the Target App (no code, no start command); its README lists pages to try and what differs from a local app.

## Development

```bash
npm run typecheck
npm test
```

Workspace: `packages/core` holds the engine, planner, voice, and outputs; `packages/cli` holds the command line. The Plan v2 types in `packages/core/src/plan/types.ts` are the contract every package consumes.
