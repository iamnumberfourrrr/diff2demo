# diff2demo roadmap

Vocabulary follows [GLOSSARY.md](../GLOSSARY.md). Architectural decisions are in [docs/adr](./adr).

## Product

**For** the developer who opened the change. **Job:** turn a Change (local git range or PR/MR URL) or a Brief into a narrated Demo of any web product, with minimal effort, on their own machine.

**North star:** share of Demos publishable with at most one manual edit. Judged by hand for now; there is no telemetry and no local run history. *Known gap:* trend data cannot be produced until a measurement is chosen.

**Distribution:** private repository and internal install for now, built to open-source standards so a public release under Apache-2.0 is a license flip, not a rewrite:

- every external dependency (planner model, voice, browser) sits behind a provider seam with a non-proprietary option
- no organization-specific defaults, hosts, or credentials in code
- no telemetry

**Platforms:** macOS and Linux fully supported; Windows through WSL only.

## Starting point (v0.1)

| Area | Today | Problem for the suite |
|---|---|---|
| Input | local `git diff <range>` filtered by a hard-coded JS/web extension list (`plan.js` `UI_GLOBS`) | non-JS stacks invisible; no PR URL or Brief |
| Planner | shells out to `claude -p` | one vendor CLI, one login |
| Voice | macOS `say` | macOS only |
| Recorder | `record.js` (Playwright launch) and `record-cdp.js` (raw CDP relay) with different Action sets | Plans are engine-specific |
| Failure | failed selector is narrated over a frozen screen | output looks done but is not publishable |
| Plan | one Action per Step; filler Steps like "And back inline." | — |
| Embedded surfaces | `mcp-host/` written by hand with captured data | not repeatable |
| Setup | CLI flags per run | not shared, not discoverable |

## Milestones

```mermaid
flowchart LR
  M1[M1 Engine] --> M2[M2 Studio] --> M3[M3 Inputs and Stages]
```

Every milestone ships with a **dogfood Demo**: a Demo of that milestone's own Change, produced by diff2demo. From M2 on, every PR that touches Studio code also carries a Demo of itself, generated locally and attached by its author. Engine-only PRs are exempt.

### M1: Engine ✓ done (v0.2.0)

TypeScript workspace with packages `core` and `cli` (`studio` arrives in M2). The Plan v2 schema is defined once in `core` and is the contract every later package consumes.

| Epic | Acceptance |
|---|---|
| **Plan v2** | A Step is one Narration plus ordered Actions; Plans have Setup. The Action set is the union of today's two recorders (`goto click fill press hover select scroll highlight wait drag`, `at`/`toAt`, `>>>` frame piercing, `text=`). A one-time `convert` rewrites `examples/`, `output/*.plan.json`, and `output/pr-xell-642/*.plan.json` to v2; then the v1 reader is deleted. `mcp-widget.plan.json` converts with "And back inline." merged into the preceding Step. |
| **One recorder** ([ADR 0001](./adr/0001-one-recording-engine.md)) | One engine with three browser sources: launch, attach to the author's browser, remote. The converted `mcp-widget` Plan records with the same Actions in launch and attach modes. `record.js` and `record-cdp.js` are gone. |
| **Rehearsal, Repair, Fingerprint** ([ADR 0005](./adr/0005-rehearsal-gates-recording.md)) | Rehearsal runs Setup and Steps with no capture and no voice. Each element-targeting Action records a Fingerprint. A failed Action is matched by Fingerprint first, then sent to the planner for Repair a bounded number of times. Any Step still failing → the run exits non-zero with a per-Step report and **no Recording**. |
| **Planner** ([ADR 0002](./adr/0002-own-planner-agent-loop.md)) | Own agent loop with read/search/list over the local worktree. Providers: Anthropic, OpenAI-compatible (covers Ollama), Claude Code CLI. Hint still supported. Repair reuses the loop. |
| **Voice** | Provider seam. Default: a bundled local open voice model that runs on macOS and Linux with no key. Optional: macOS `say`, OpenAI, ElevenLabs. A full render succeeds on a Linux machine with no network voice provider. |
| **Config and Auth Profiles** ([ADR 0006](./adr/0006-config-and-stages-committed.md)) | `diff2demo init` detects start command, base URL, and UI paths, asks for the rest, and writes the committed config. UI paths replace `UI_GLOBS`, so a Rails/Django/Phoenix template change is planned. `diff2demo auth login <profile>` saves a signed-in identity to the user directory. Provider keys never appear in the repository. |
| **Outputs** | Per Demo: MP4, SRT, one chapter per Step, a Preview, and a Guide (Markdown, one screenshot per Step). |

**Dogfood Demo:** a feature Change in `sample-app/` plus the MCP widget Stage, rendered end to end by the v2 engine. One Step is deliberately broken (stale selector) so the Demo visibly shows Repair recovering it.

**Shipped:** the dogfood Demos are in `../output/m1-dogfood/`.

- `priorities.*` was planned by the live planner from `sample-app`'s priority Change. Its Step 5 was deliberately broken (`#sort-by-priority`) and repaired, as shown in `priorities.report.md`.
- `mcp-widget-stage.*` is the MCP widget on its Stage. The same Plan records with the launch, attach, and remote browser sources.
- A full render passes on Linux (the Playwright noble image, arm64) with the local voice and no API keys.

**Known limits:**

- Recording frames are encoded after capture, so an end-to-end render takes several times the Demo's length (a 34 s Demo took about 70–85 s on an M-series Mac).
- In attach mode, output is bounded by the size of the author's tab.
- Only the Claude Code planner has run against a live model. The Anthropic, OpenAI-compatible and OpenRouter providers are verified against their wire formats only; the OpenRouter default (Muse Spark) has not run live yet.

### M2: Studio ✓ done (v0.3.0)

`diff2demo studio` serves a local web UI ([ADR 0003](./adr/0003-local-studio-no-hosted-service.md)) over the same `core`.

| Epic | Acceptance |
|---|---|
| **Projects** | Open a repository; edit its config in a form; create a Demo from a local Change. |
| **Step editor** | List of Steps; edit Narration and Actions; reorder; add or remove; edit Setup. Every edit is validated against the Plan v2 schema. |
| **Element picker** | Clicking an element in the live Target App sets the Action's selector and Fingerprint. |
| **Voice preview** | Play any Step's Narration in the configured voice before rendering. |
| **Rehearsal view** | Run Rehearsal; per-Step pass/fail; Repairs shown as diffs of the Plan the author accepts or rejects. |
| **Re-record one Step** | Re-recording one Step changes only that Step's segment of the Demo; the rest is not re-filmed. |
| **Render queue** | Queue renders; view the Demo, Preview, and Guide in place. |
| **Auth Profiles** | Log in to the Target App from the Studio; choose the profile per Demo. |

**Dogfood Demo:** the Studio is itself a Target App. diff2demo films the M2 Change of the Studio, running against its own localhost instance.

**Shipped** (commit `M2: Studio`), verified against the live server and the real planner on `sample-app`:

- Plan from a Change, then a Rehearsal with a live Repair proposal, accepted or rejected.
- Render, then re-record one Step: after a Narration edit only that Step's segment changed (+5.12 s); every other Step kept its length.
- The picker resolved the clicked button to a unique selector plus Fingerprint.
- Per-Demo Auth Profile, voice preview, and a job queue with cancel.
- Look: the Storyboard direction ([packages/studio/DESIGN.md](../packages/studio/DESIGN.md)). The design finish review returned *ship*.
- Dogfood: `../output/m2-dogfood/studio.*`, a 78.6 s Demo with 9 Steps. The live planner wrote it from the M2 commit, using the repo's own `diff2demo.config.json` (`uiPaths` limited to the Studio UI). All 9 Steps passed Rehearsal on the first run. It was filmed against a second Studio instance and tours a rendered Demo, the Repaired Step 5, Outputs, and a failed Demo's red-pencil ring.

Demos live in the user directory ([ADR 0007](./adr/0007-studio-demos-in-user-directory.md)). Narration-only edits keep a Demo rendered, so a reworded Step can be re-recorded alone; edits to Actions or Setup require a new Rehearsal. *(Superseded by M2.1: Rehearsal and re-recording became per-Step Takes.)*

**Known limits:**

- Jobs and pending Repair decisions live in memory. A Demo left mid-job when the Studio stops is settled on the next start: back to draft, or to an error that asks you to plan again.
- One job runs at a time; a job waiting for your Repair decision lets the next one run.
- The Studio targets desktop browsers; below about 760 px wide the top bar clips.

### M2.1: Takes and Projects

| Epic | Acceptance |
|---|---|
| **Takes** ([ADR 0008](./adr/0008-steps-filmed-one-take-each.md)) | Rehearsal is gone. Each Step is filmed into its own Take; the Steps before it are replayed unfilmed. A failing Step gets no Take and is Repaired, then filmed again. Render joins the Takes without a browser. The CLI keeps Takes beside `--out` and films only Steps without a current one. |
| **Cut waits** | `waitUntil` (element visible or hidden, text, URL, network idle) and `wait` take `cut`: filming pauses while the Target App works, and the video jumps to the result. |
| **Grouped Changes** | Plan one Demo from several commits: contiguous commits as one range, others as one diff per commit. |
| **Branches** | Switch branch, fetch and pull from a Project card; refused while a job runs for the Project. |
| **Workspace** | Collapsible Project cards; a Projects sidebar and several Demos open as tabs. |

**Shipped** (commit `Takes replace Rehearsal…`), verified on `sample-app` and in the Studio:

- CLI: 7 Steps filmed into 7 Takes, including a Step with a 4 s cut `wait` and a cut `waitUntil`; that Take is 4.2 s long, the length of its Narration. A second run with nothing changed filmed nothing and only joined the Takes. `--retake 4` filmed Step 4 alone and kept the other 6 Takes.
- Studio: *Film every Step* showed live marks per Step, with each Take playable as soon as it landed. Editing Step 4 (new Narration plus a cut *Wait until*) marked it *Changed* and Steps 5–7 as drifted; *Film 1 Step* re-filmed it alone; Render joined the Takes into a Rendered Demo with no browser.
- Grouped Changes (contiguous range or one diff per commit), the branch control, collapsible cards, the sidebar and two Demo tabs were checked in the browser.
- Dogfood: `../output/m2.1-dogfood/studio.*`, a 71 s Demo with 9 Steps. The live planner (claude-code) wrote it from this commit, and every Step was filmed on the first try against a second Studio instance with an isolated `DIFF2DEMO_HOME`.

### M2.2: Live Page

Define Steps on the live Target App instead of in forms, with no Playwright or web-development knowledge. The Demo workspace becomes: Live Page in the center (Storyboard behind a toggle), Steps in a collapsible right pane.

| Epic | Acceptance |
|---|---|
| **Live Page** ([ADR 0009](./adr/0009-live-page-streamed-from-engine-browser.md)) | Each open Demo shows its Target App streamed from the engine's browser (launch with the Auth Profile, attach, or remote), driven by hand: pointer, wheel, keyboard, copy, paste, and an address bar. It freezes while a filming job runs on that Demo and closes with its tab or after 10 min hidden. A signed-in app that refuses framing works. A launched or remote browser carries the author's locale and timezone and no headless or automation marks, so a live website treats it like a visitor's. |
| **Start Point** | Every new Demo opens on its Start Point: start path and Auth Profile, plus *Sign in on the Live Page, then save as an Auth Profile* (launch and remote only). Browser source and viewport are shown read-only from the Project config. A planned Demo whose Project already has an Auth Profile skips it. |
| **Pick** | Arm Pick, hover highlights elements, click one, choose Click / Type into / Choose option / Hover / Highlight / Drag to; the Action is appended to the selected Step with selector and Fingerprint and performed on the Live Page. "Pick on page" on an existing Action re-targets it. The modal picker is removed. |
| **Off the Plan** | When the Live Page has left the URL where the Plan leaves it, a Pick or Teach offers *Add "Go to <path>" first* or *Replay to here*. *Replay to Step N* is always available. |
| **Teach** | While Teach is on, clicks (double-clicks as one double click), final field values, option choices, Enter/Escape/Tab/shortcuts, wheel turns of the page (one scroll per direction), drags from one element onto another (not text selections), and address-bar navigation are appended to the selected Step as Actions; a late-appearing next element gets a *Wait until visible* before it. *Next Step* starts an empty Step. |
| **Step pane** | Steps as an accordion; the selected Step's Actions read as plain language ("Click the **Save** button"), selectors behind *Advanced*. Collapsing leaves a rail of Step numbers. |
| **Blank Demo** | Create a Demo on a Project with a title only: no Change, no planner. |
| **Plan without a commit** | Uncommitted work (modified, staged and new files under the project folder; a repository with no commits works) is a Change: the first row of Changes in the Studio, `--uncommitted` in the CLI. A Brief plans a Demo with no Change and no git: the planner reads the Target App's start page as it is now (Studio *Plan from a Brief*, CLI `--brief`). A project in a subfolder of its repository lists only the commits touching that folder. |
| **Draft Narration** | Per Step and for every empty Step, the planner drafts one Narration line from the Step's Actions and the page. Filming refuses a Step with empty Narration. |
| **UI SDK** ([ADR 0010](./adr/0010-ui-sdk-behaviors-for-studio-controls.md)) | Every new control above, plus the Plan/Outputs tabs, the Demo menu and the Action kind select, uses UI SDK behaviors in the Storyboard look. |

**Dogfood Demo:** a Blank Demo of the Studio itself, its Steps Taught and Picked on the Live Page of a second Studio instance, Narration drafted, then filmed and rendered.

**Built** (not yet released), verified against a throwaway Target App that signs in with a cookie and sends `X-Frame-Options: DENY`:

- In the Studio UI, driven like an author: a Blank Demo opened on its Start Point; signing in on the Live Page and *Save the sign-in as* wrote an Auth Profile and selected it; Teach turned a hand-made session into `goto /tasks`, `fill #q "milk"`, `press Enter`, `select #status open`, `click` the report button, `waitUntil visible #dl` (the report takes 2 s) and `click #dl`; Pick added *Highlight* on a button; browsing home by hand and then Picking showed *off the Plan*, and *Add "Go to /" first* wrote the `goto` before the click.
- Filming a Step without Narration was refused with its Step number; *Draft Narration* wrote the line through the claude-code planner.
- Tests: Teach (including double-click, drag past a card that follows the pointer, a text selection that is not a drag, and merged wheel turns), frames, hover and pick labels, copy, and Replay run against a real headless Chromium (`packages/core/test/live.test.ts`); the launched browser's user agent, `navigator.webdriver`, locale and timezone in `packages/core/test/browser.test.ts`.
- A website Target App (`examples/live-site/`) with no start command opens even when it answers slowly or with a bot check's error status; a local `url` with nothing answering is still an error.
- Tests: uncommitted work read as a Change before the first commit and after it, scoped to the project folder, with folder-relative paths (`packages/core/test/change.test.ts`); a subfolder project's commit list (`packages/studio/test/changes.test.ts`).

**Not yet done:** the dogfood Demo.

**Known limits:**

- Off the Plan compares addresses: a single-page app that changes without changing its URL is not detected.
- Hovering is not taught (Pick adds it). Horizontal scrolling is not taught, and a taught scroll turns the wheel wherever the pointer is when replayed, so a scroll inside a panel may scroll the page instead.
- A drag is taught onto the element under the pointer at the release, which may be a child of the drop area rather than the area itself.
- Native `<select>` popups are not part of the page's frames; the Studio shows their options as its own menu.
- Bot checks that look past the user agent and `navigator.webdriver` (CAPTCHAs, fingerprinting) still stop a launched browser; use attach for those sites.

### Release: single binary and `doctor`

`diff2demo` ships as one executable per platform: the CLI, the planner, the browser engine (raw CDP), the Studio server and the Studio web UI (Rust compiled to wasm, embedded gzipped). It is a Rust workspace, not a compiled JavaScript runtime: [ADR 0012](./adr/0012-rewrite-in-rust-for-the-smallest-binary.md) supersedes the `bun build --compile` route of [ADR 0011](./adr/0011-single-binary-with-fetched-prerequisites.md), which produced 101 MB. ADR 0011's principle holds: whatever cannot live inside the binary is fetched by `setup` and checked by `doctor`. Build, test and release commands: [BUILDING.md](./BUILDING.md).

**Measured** (`scripts/release.sh`, macOS arm64, 2026-11-20): the release binary with the Studio UI is **1,967,888 bytes**. The wasm UI is 447,793 bytes gzipped of that.

| Epic | Acceptance |
|---|---|
| **`diff2demo doctor`** | One line per prerequisite of the *configured* Demo path: `ok`, `warn`, `fail` or `skip`, each non-ok with the exact fix. Exit 0 with no `fail`, 1 otherwise. `--json` (stable shape: `{ok, checks:[{id,status,message,fix}]}`), `--fix` (runs `setup`), `--online` (network checks). Reads `diff2demo.config.json` if present, else checks the defaults. |
| **`diff2demo setup`** | Downloads what is not in the binary into `<userDir>`: `voice` (ONNX Runtime and the Kokoro model), `chromium` (Chrome for Testing) and `ffmpeg`. Lists each piece with its size and asks once (`--yes` skips the question, `--only voice\|chromium\|ffmpeg` picks one). Idempotent. A provider that does not use a piece never downloads it. |
| **Self-contained runtime** | The Studio UI is embedded; ffmpeg, Chrome and the voice runtime are resolved at run time from `DIFF2DEMO_FFMPEG` / `DIFF2DEMO_CHROME`, then `<userDir>`, then `PATH`, never from the build machine. |
| **Release pipeline** | A `v*` tag builds on each platform (`darwin-arm64`, `darwin-x64`, `linux-x64`, `linux-arm64`) on a runner of that platform, runs [`scripts/smoke.sh`](../scripts/smoke.sh) on the built binary in a fresh user directory, and attaches the binary, its `.sha256` and `metrics-<platform>.json` to a GitHub Release of the private repo. `--version` prints the version. |
| **Metrics** | The smoke test writes `metrics.json`: binary size and render wall time per Demo minute. A tag's CI compares both with the previous release's (`scripts/compare-metrics.sh`) and flags a change above 10 % as a warning, never a failure ([charter](./CHARTER.md), decision 4). The render number comes from the run ledger (`diff2demo stats`). |
| **Run ledger** | Every `plan`, `render` and Studio job appends one line to `<userDir>/ledger.jsonl` (provider, Step count, Repairs, edits against the planner's own Plan, filming and wall time, outcome). `diff2demo stats [--json]` prints the north star and its parts. Local only; deleting the file clears it. |
| **Install** | [`install.sh`](../install.sh): detects the platform, downloads `diff2demo-<platform>` and its `.sha256` with `curl`, verifies the checksum, installs to `~/.local/bin`, then runs `diff2demo setup` and `diff2demo doctor`. Works with no token once the repo is public; while it is private it falls back to `GITHUB_TOKEN` or a signed-in `gh`. Re-run it to upgrade. Tested against a local server: install, checksum mismatch (nothing installed) and missing asset. macOS: the binary is ad-hoc signed by the linker; Developer ID signing and notarization wait for the public release. |

**Doctor checks.** Each has a stable id, runs on its own, and a failing check never stops the rest. A check is `skip` when the configured Demo does not use it.

| id | Checks |
|---|---|
| `platform` | macOS or Linux on x64 or arm64 (Windows through WSL) |
| `userdir` | `<userDir>` exists, is writable, has free space |
| `git` | `git` on `PATH`; the folder is a repository when a Change is requested |
| `curl` | `curl` on `PATH` (all HTTPS goes through it) |
| `config` | `diff2demo.config.json` parses and validates |
| `ffmpeg` | the resolved ffmpeg runs |
| `chrome` | a Chrome or Chromium is found and launches |
| `browser-attach` | only for `browser.source: attach`: the author's Chrome answers |
| `browser-remote` | only for `remote`: the endpoint accepts a connection |
| `voice` | per provider: Kokoro runtime, model, `espeak-ng`; `say` exists; OpenAI or ElevenLabs key present |
| `planner` | a provider resolves with its key, or `claude` is on `PATH` |
| `port` | the Studio port (default 4545) is free |
| `network` | `--online` only: the hosts the missing pieces and configured providers need |
| `secrets` | a `.env` found upward is git-ignored |

**Smoke test (release gate):** `scripts/smoke.sh <binary> <demo-app binary>` in a fresh `DIFF2DEMO_HOME`: `--version`; `setup --yes`; `doctor --json` has no `fail`; `studio` serves the embedded UI (not the "UI not built" page) and `app.wasm`; `render --plan examples/demo-app/smoke.plan.json` with the Kokoro voice writes the Demo, captions, Preview, Guide and report; `stats` shows the run; `metrics.json` is written.

**Known limits (decided):**

- The binary is not offline-complete: the Kokoro runtime and model, Chrome and ffmpeg are downloaded once by `setup`. An air-gapped install copies `<userDir>` from another machine; `doctor` names what is missing.
- `git`, `curl`, `espeak-ng`, and `claude` for the `claude-code` planner stay external prerequisites; they are checked, not bundled.
- Release assets are in a private repository until v2.0, so the installer uses `gh`.
- Windows stays WSL-only; the Linux asset is the one WSL uses.

### M3: Inputs and Stages

| Epic | Acceptance |
|---|---|
| **PR/MR URL** ([ADR 0004](./adr/0004-target-app-runs-from-local-checkout.md)) | GitHub, GitLab, and Bitbucket URLs resolve to the branch fetched into a temporary worktree; planner and start command use that worktree; the worktree is removed afterwards. Preview deployments are ignored. |
| **Brief** | Built early in M2.2 (*Plan without a commit*): Studio *Plan from a Brief* and CLI `--brief`, planned from the start page's accessibility snapshot. The planner now also reads up to eight pages the start page links to ([ADR 0014](./adr/0014-plans-without-the-live-page.md)); pages reached only by clicking a button are still unseen. |
| **Stages** | When a Change touches a surface that cannot be visited directly, the planner proposes a Stage (page plus captured data). The author reviews it in the Studio and commits it to the repository. Storybook story URLs work as Stages with no authoring. `mcp-host/` is replaced by a committed Stage. |

**Dogfood Demo:** the Studio flow of a Stage proposal, reviewed and committed, followed by the Demo that uses it.

## Later (decided, not scheduled)

- **GitHub Action and PR comment:** headless render on PRs that posts one comment with the Preview, the Demo link, the Plan, and the filming report. Same-repo PRs only; fork PRs are never run ([ADR 0004](./adr/0004-target-app-runs-from-local-checkout.md)). Optional bucket storage (S3/R2/GCS) for permanent links ships with it, since the comment is its only consumer.
- **Public release:** flip to open source under Apache-2.0.
- **Mobile** ([ADR 0013](./adr/0013-mobile-apps-as-a-platform.md)): mobile web through phone device presets; Android apps over `adb`; then iOS Simulator apps over WebDriverAgent; then the Studio's Live Page and Pick for apps.

## Out of scope

Native desktop and CLI/terminal surfaces · hosted service · telemetry · native Windows · timeline video editing · preview-deployment Target Apps · API-backed repository reading · renaming (the name stays diff2demo).

## Implementation choices left to the engineer

None of these change product behavior. Decide them in the relevant PR:

- which local voice model to bundle
- how many Repair attempts to allow by default
- the config file name and the Stage directory
- the Studio frontend framework
- how a single Step's segment is spliced back into an existing Demo
