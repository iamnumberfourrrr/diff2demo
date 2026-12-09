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

Vocabulary: [GLOSSARY.md](GLOSSARY.md). Charter: [docs/CHARTER.md](docs/CHARTER.md). Roadmap: [docs/ROADMAP.md](docs/ROADMAP.md). Decisions: [docs/adr](docs/adr).

## Install

One native binary (`diff2demo`, about 2 MB with the Studio's web UI), macOS or Linux (Windows through WSL). It carries no runtime: the pieces that are not ours are fetched once, or found on your machine.

```bash
curl -fsSL https://raw.githubusercontent.com/iamnumberfourrrr/diff2demo/main/install.sh | sh   # checksum-verified; runs setup and doctor
# or build it yourself:
scripts/release.sh                      # Studio UI + target/release/diff2demo
install -m755 target/release/diff2demo ~/.local/bin/
diff2demo setup                         # downloads what is missing (asks first)
diff2demo doctor                        # checks every prerequisite of your Demo path
```

Until the repository is public, `install.sh` needs `GITHUB_TOKEN` or a signed-in `gh`.

| Needs | Where it comes from |
|---|---|
| `git`, `curl` | your system (HTTPS for the planner and voice APIs goes through `curl`) |
| ffmpeg | `$DIFF2DEMO_FFMPEG`, `<user dir>/bin/ffmpeg`, or `ffmpeg` on PATH; `diff2demo setup` downloads a static build |
| Chrome | `$DIFF2DEMO_CHROME`, Chrome for Testing from `setup`, or an installed Chrome/Chromium |
| Kokoro voice (default) | `setup` downloads the ONNX Runtime library, the model (~90 MB) and the voice; `espeak-ng` comes from your package manager (`brew install espeak-ng`, `apt install espeak-ng`) |
| a planner | `diff2demo planner` walks you through it (below); or set one of `OPENROUTER_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, or have the `claude` CLI |

`diff2demo doctor [--json] [--fix] [--online]` prints one line per check (`ok`, `warn`, `fail`, `skip`), each with the exact fix; it exits 1 on any `fail`. `--fix` runs `setup` for what is missing.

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
| `diff2demo plan --brief "Sign in and export a report"` | plan from a Brief: the planner reads the Target App as it is now, the start page and up to eight pages it links to; no Change, no git needed |
| `diff2demo teach [--talk] [--start-path /tasks] [--title "…"]` | **Teach in a browser window:** a window opens on the Target App, you show the Demo once, and diff2demo writes the Steps and films them cleanly. Press *New Step* in the page as you move on and *Done* at the end. `--talk` makes it a Talk-through: say what you are showing and your words become the Narration. `--no-film` stops at the Plan |
| `diff2demo import tour.spec.ts` | **Import** a Chrome DevTools Recorder export (`.json`), a Playwright test or a Cypress test as a Plan. Clicks, typing and checks become Steps (`expect(…).toBeVisible()` becomes a wait), `test.step` names become the Narration to start from, and what has no Action is listed. Nothing is run |
| `diff2demo rewrite --plan f.plan.json "skip Step 3"` | a **Rewrite:** the planner changes the Plan the way you say and leaves the rest alone, so untouched Steps keep their Takes |
| `diff2demo render --plan f.plan.json [--retake 2,5]` | film the Steps without a current Take, then write the Demo; no planning |
| `diff2demo auth login <profile>` | sign in once in a visible browser; reuse with `--profile <profile>` |
| `diff2demo stats` | the share of Demos publishable with at most one edit, Repair recovery, filming and render time, per planner: read from `<userDir>/ledger.jsonl`, a local file nothing leaves (`--json` for scripts) |

Typical loop: `plan`, edit the JSON (or `rewrite` it), `render --plan`, edit a Step, `render --plan` again (only that Step is filmed).

`teach` watches a visible Chrome that diff2demo starts, or a tab in your own Chrome with `--browser attach`, where you are already signed in. Nothing is installed in the browser. It writes what a hand does: clicks, what you typed into a field, choices, Enter and shortcuts, scrolls, drags and addresses you go to; clicks on blank space are left out. A typed password ends up in the Plan as plain text, so sign in with an Auth Profile instead. When a Step has no Narration (no Talk-through), the planner drafts it; without a planner the Plan is saved for you to write the lines.

A Talk-through records the default microphone with ffmpeg (`DIFF2DEMO_MIC=format:device` picks another, e.g. `avfoundation::1`) and sends the sound to a transcriber: OpenAI's `whisper-1` with `OPENAI_API_KEY`, or any server that speaks the same `/v1/audio/transcriptions`, such as a local Whisper server, with `"transcriber": { "baseUrl": "http://localhost:8000" }`. With a local server nothing leaves your machine.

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
  - **Plan from a Brief:** say what the Demo should show. The planner reads the Target App as it is now, the start page and up to eight pages it links to, and writes the Steps from what it sees, so a project with no git (a live website) can be planned too. Only links are followed; links that read like sign-out or delete are never opened.
  - **Show it in a browser:** a browser window opens on the Target App. Show the Demo there once and press *Done*; the Studio writes the Steps as a new Demo. Tick *Talk-through* to have what you say become the Narration.
  - **Import:** choose a Chrome DevTools Recorder export, a Playwright test or a Cypress test. The Studio says what it read and what it left out, then creates the Demo.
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
  - **Rewrite** (under the Steps): say what to change, e.g. *skip Step 3* or *end on the report*, and the planner changes the Plan. What changed is listed, and Steps it left alone keep their Takes.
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

UI development: `scripts/build-ui.sh`, then rebuild `diff2demo` (the UI is embedded gzipped); see `crates/d2d-ui/README.md` for the dev loop against a mock API.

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
  "transcriber": { "baseUrl": "http://localhost:8000", "model": "whisper-1" },
  "repairAttempts": 2,
  "outWidth": 1920
}
```

Only `url` is required (or `app`, for an Android app: see [Mobile](#mobile)). `device` shows the web app as a phone. Every key has a CLI flag (`--help`).

- **`uiPaths`**: git pathspec globs whose changes count as UI, e.g. `app/views/**` (Rails) or `**/templates/**` (Django). Leave it empty to use the whole Change.
- **`browser.source`** (talks the Chrome DevTools Protocol; there is no Playwright):
  - `launch` (default): a clean headless Chromium.
  - `attach`: a background tab in a running Chrome, using that browser's signed-in session. Only diff2demo's own tab is touched, and ending the session disconnects without closing the browser.
    - **Your own Chrome** (`endpoint` empty or `"auto"`, the default): in Chrome 144 or later, open `chrome://inspect/#remote-debugging` and turn remote debugging on. diff2demo finds the address Chrome writes, `DevToolsActivePort` in your Chrome profile folder, and Chrome asks you to **Allow** each connection; every filming run is one connection.
    - **A separate debugging Chrome** (`endpoint: "http://127.0.0.1:9222"`), when you'd rather not be prompted. Since Chrome 136 this needs its own profile; sign in to your app there once:

      ```bash
      "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
        --remote-debugging-port=9222 --user-data-dir="$HOME/.config/diff2demo/chrome"   # Linux: google-chrome …
      ```

  - `remote`: a browser service, with `endpoint` set to a CDP `http://` or `ws://` endpoint (Playwright's own server protocol is not spoken).
- **`voice.provider`**: `kokoro` (default) is local and offline after a one-time ~90 MB model download. Also `say` (macOS), `openai`, and `elevenlabs`.
- **`planner.provider`**: `openrouter` (default, model `meta/muse-spark-1.3-contributor`), `anthropic`, `openai`, or `claude-code` (the `claude` CLI). For Ollama or any other OpenAI-compatible server, use `{ "provider": "openai", "baseUrl": "http://localhost:11434/v1", "model": "…" }`. If omitted, the first available of an Anthropic key, an OpenAI key, an OpenRouter key, or `claude` on PATH is used.

- **`transcriber`** (only for a Talk-through): who writes down what you said. Omit it to use OpenAI with `OPENAI_API_KEY`; set `baseUrl` for any OpenAI-compatible transcription server.

Keys never go in the repo. `diff2demo planner` is the guided way: it shows what would be used now, lets you choose OpenRouter, Anthropic, OpenAI, Claude Code or a local OpenAI-compatible server (Ollama), takes the key without echoing it, saves it in `<user dir>/.env` (mode 0600, shared by every project), sends one real one-line request to prove it works, and can record the choice in `diff2demo.config.json` (no key). A mistyped key is not saved unless you say so. `--planner P[:MODEL] [--planner-url URL] [--yes] [--no-test]` skips the questions. A `.env` found upward from the working directory wins over the user one; the environment wins over both. Or set `OPENROUTER_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, or `ELEVENLABS_API_KEY` in the environment or in a `.env` file (diff2demo reads the nearest `.env` walking up from the working directory). Auth Profiles and voice models live in `~/.config/diff2demo` (`$DIFF2DEMO_HOME` overrides it). `.env` files are git-ignored.

## Mobile

Phones are a **Platform** ([ADR 0013](docs/adr/0013-mobile-apps-as-a-platform.md)).

**Mobile web**: add `"device": "iphone-16"` to the config to film the web app as that phone: its viewport, pixel ratio, user agent and touch (every click becomes a tap). Presets: `iphone-16`, `iphone-16-pro-max`, `iphone-se`, `pixel-8`, `galaxy-s24`, `ipad-mini`. Everything else works as on the desktop.

**Android apps**: give the config an `app` instead of (or beside) `url`:

```json
{
  "app": {
    "platform": "android",
    "id": "com.example.shop",
    "build": "./gradlew assembleDebug",
    "path": "app/build/outputs/apk/debug/app-debug.apk",
    "emulator": "Pixel_8_API_35",
    "scheme": "shop"
  }
}
```

`id` is the package name and is the only required key. `build` runs from the repo root before filming, `path` is installed with `adb install -r`, `emulator` (an AVD name) is booted when no device is connected, `serial` picks one of several, `activity` overrides the launcher activity, and `scheme` turns `goto /orders/7` into the deep link `shop://orders/7`. Plans for the app carry `"platform": "android"`; the planner writes it when the config has an Android `app`.

Everything goes through `adb`, so nothing is installed on the phone: the screen is read with `uiautomator dump`, Actions are `input tap|text|swipe|keyevent`, and each Take is filmed with `screenrecord`. Taps and highlight rings are drawn onto the video afterwards, and the status bar is put in Android's demo mode (12:00, full battery). `diff2demo setup --only adb` downloads platform-tools if Android Studio is not installed; `diff2demo doctor` checks adb and the device.

On Android, selectors read the accessibility tree: `id=save` (resource-id, also `#save`), `desc=Open cart` (content description), `text="Pay now"` (exact) or `text=pay` (part, any case), `role=button[name="Pay now"]` (roles `button`, `textbox`, `checkbox`, `switch`, `radio`, `slider`, `img`, `text`, `list`), `class=Button`, and `A >> B` / `A >> nth=1`. `click` taps, `fill` taps, clears and types (ASCII), `press` takes one key including `Back` and `Home`, `scroll` swipes. `hover`, `select`, click modifiers and `waitUntil url` mean nothing on a phone and are refused when the Plan is read.

Filming needs a device, an emulator (hardware virtualization: macOS, or Linux with KVM), or a USB phone with USB debugging on. Android Plans are filmed with the CLI (`diff2demo render --plan …`); the Studio's Live Page and Pick for apps come later. iOS Simulator apps are next, over WebDriverAgent (macOS only).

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

Selectors are CSS, `text=…`, `role=button[name="Export"]`, or the other selector forms the planner is told it may use (see `crates/d2d-cdp`). `frame >>> inner` enters an iframe.

Filming stores a `fingerprint` on each element Action. When a selector stops matching, the Fingerprint finds the element again before the planner is asked.

Examples:

- `examples/tasks-search.plan.json`: for `../sample-app`.
- `examples/mcp-widget-stage.plan.json`: an MCP App widget on its Stage, `../mcp-host`.
- `examples/demo-app/`: Acme Tasks, a signed-in Target App with no dependencies for trying the Live Page (`diff2demo studio examples/demo-app`); its README lists what to try on each page.
- `examples/android-shop.plan.json`: an Android app Plan (`"platform": "android"`), with the `app` config in the Mobile section.
- `examples/live-site/`: a public website as the Target App (no code, no start command); its README lists pages to try and what differs from a local app.

## Development

Build, test and release steps: [docs/BUILDING.md](docs/BUILDING.md).

```bash
cargo test --workspace --exclude d2d-ui --exclude demo-app   # engine, planner, media, Studio server
cargo test -p d2d-ui                                         # the UI's host-side logic
scripts/build-ui.sh                                          # builds the wasm UI into crates/d2d-ui/dist (embedded by the next build)
scripts/release.sh                                           # release binary + its size
```

Crates: `d2d-types` (Plan v2, config, user state, HTTP via curl), `d2d-http` (the Studio's HTTP server), `d2d-cdp` (the browser engine over the Chrome DevTools Protocol), `d2d-live` (the Live Page), `d2d-ai` (Change, planner, authoring), `d2d-media` (ffmpeg, voices, outputs), `d2d-kokoro`, `d2d-run` (Takes and the render pipeline), `d2d-studio` (the Studio server), `d2d-api` (the DTOs shared with the UI), `d2d-ui` (the Studio UI, Rust compiled to wasm), `d2d-setup`, and `diff2demo` (the CLI). The Plan v2 types in `crates/d2d-types/src/plan.rs` are the contract every crate consumes. Why it is built this way: [ADR 0012](docs/adr/0012-rewrite-in-rust-for-the-smallest-binary.md).
