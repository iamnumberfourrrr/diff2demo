# diff2demo product charter

Owner's view of where the product goes and why. Vocabulary: [GLOSSARY.md](../GLOSSARY.md). Shipped scope and per-milestone acceptance: [ROADMAP.md](./ROADMAP.md). Decisions: [docs/adr](./adr). This document sets direction and priority; where it and the ROADMAP disagree on *what comes next*, this one wins and the ROADMAP is updated.

## One line

**A pull request that carries its own demo, made on the author's machine in the time it takes to read the diff.**

## Who and what job

| | |
|---|---|
| **User, Studio** | Anyone who needs to show or review what a web product does: a PM, designer, QA or support engineer, or a developer who prefers clicking. No terminal, git, selectors or JSON required. |
| **User, CLI and CI** | The engineer who opened the Change. PR/MR URLs, ranges, scripts, CI. |
| **Job** | Show a reviewer, a PM, or a customer-facing team what changed in a web product, with the author's effort measured in minutes and edits in single digits. |
| **Alternative today** | Record a screen by hand, stumble, re-record, add a voice-over nobody likes, or skip the demo and write "see screenshots". |

## Why we win

Four properties, each one a decision already taken. Each is a reason to say no to a feature that erodes it.

1. **Local.** Code, credentials, Takes and Demos never leave the machine; the only network calls are the planner and voice providers the author chose ([ADR 0003](./adr/0003-local-studio-no-hosted-service.md), no telemetry). Teams that cannot send an unreleased UI to a SaaS can use us.
2. **Small and boring to install.** One executable (2.0 MB with the Studio UI: 2,001,360 bytes on 2026-11-20; the Node build was 101 MB). Size is a feature the competition cannot copy without a rewrite, and it is what makes "install it in CI in two seconds" and "ship it to every laptop" real ([ADR 0012](./adr/0012-rewrite-in-rust-for-the-smallest-binary.md)).
3. **Honest output.** A Step that cannot be filmed produces no Demo and a report, never a Demo that narrates a frozen screen ([ADR 0005](./adr/0005-rehearsal-gates-recording.md), [0008](./adr/0008-steps-filmed-one-take-each.md)). Repair and Fingerprints make that bar reachable.
4. **Editable at the Step.** One Take per Step means a wrong sentence costs one Step's filming, not the whole video. The Plan is a committed, reviewable file.

## What we are not

Hosted service · telemetry · native desktop or terminal surfaces · timeline video editing · native Windows · preview-deployment Target Apps. These stay out of scope until this charter is revised. Mobile apps (Android, iOS) and mobile web came into scope on 2026-11-28 ([ADR 0013](./adr/0013-mobile-apps-as-a-platform.md)). The most tempting one is a hosted tier; it breaks properties 1 and 2 and would need its own product.

## Where we are (2026-11-20)

| Area | State | Evidence gap |
|---|---|---|
| Engine, Takes, Repair, outputs | Rust rewrite on branch `rust-rewrite`; CLI, Studio server, wasm UI, Kokoro voice, CDP recorder, `doctor`, `setup`, `voices`, `planner`, `stats`. Workspace tests pass | Verified on macOS arm64 against `examples/demo-app` only |
| Studio (Film, Render, Teach, Replay, Pick, Repair) | Driven in a real browser against the Rust server (criterion 1 above) | From commits, Storyboard, Repair reject, Studio login window, git controls |
| Planner providers | claude-code and OpenRouter run live; Anthropic and OpenAI-compatible verified on the wire only | No retry on a transient upstream error (one OpenRouter 404 in five runs) |
| Release pipeline, CI, `install.sh` | Written; `install.sh` tested against a local server (install, checksum mismatch, missing asset); `scripts/smoke.sh` passes on macOS arm64 | No Actions run; no real release downloaded |
| Platforms | macOS arm64 | Linux x64/arm64, macOS x64 unverified |
| Old TypeScript | Deleted from the tree; tag `ts-final` | Tag is local until pushed |
| North star | **Measurable**: `diff2demo stats` | Two Demos in the ledger, both mine: no claim about the product yet. First real number needs the 30-Demo dataset of the v2.0 gate |
| Speed | 1.79× the Demo's length on an idle M5 (68.6 s Demo, 122.8 s wall); 2.1× while the machine was loaded | Above the 1.5× target, below the 2× plateau signal. Per-phase timings are not recorded, so the 34 s outside filming is unexplained |

The product is feature-complete for its first audience, runs end to end on one platform, and can now measure itself. It is still unproven on other platforms, with other planners, and against the north star at any sample size. The next quarter is about proof and speed, not features.

## North star, made measurable

*Share of Demos publishable with at most one manual edit.* Measured from a local file, no telemetry:

- A **local run ledger** in `<userDir>/ledger.jsonl` (append-only JSONL, one line per plan, film or render run): provider, Step count, Steps that needed a Repair and how many were filmed after one, `editedSteps`, filming and wall time, Demo length, outcome (`rendered`, `failed` with the Step, `abandoned`).
- `diff2demo stats` prints the north star and its parts from that file; `--json` for scripts. The author can paste the output into an issue if they choose. Nothing is sent anywhere.
- `editedSteps` is the number of Steps that differ between the planner's own Plan (kept beside the Demo as `planned.json`, or `<out>.planned.json` for the CLI) and the Plan finally rendered: the larger Plan's length minus the longest run of identical Steps they share, Fingerprints ignored. A reworded, inserted or deleted Step each counts 1. **Accepted Repairs count as edits** unless the Repair restores the planned text, which is the honest reading: a Demo that needed a Repair did not come out right the first time. A Demo is *publishable* when it rendered and `editedSteps` ≤ 1; Demos with no planner's Plan (Blank, hand-written) are left out of the denominator. The latest render of each Demo is the one counted.
- Studio filming time includes the author's waiting on a Repair decision, so the ledger keeps `wallMs` for those runs and leaves `filmingMs` to the CLI.

Target: ≥ 60 % of rendered Demos at ≤ 1 edit on the dogfood set by v1.0; ≥ 80 % for the public release (v2.0). These are starting guesses; set them after two weeks of ledger data and write the real numbers here. The ledger records filming time and Demo length; `scripts/smoke.sh` records binary size and render pace per release in `metrics.json`, so performance (decision 4) is measured by the same two files.

## Greatness bar

"Greatest of all time" is not measurable; "the default way a web change is shown" is. We are great when each line below is true and the ledger can show it. None of them relaxes a principle below: ambition raises the bar on reliability, it does not buy scope.

| Claim | Measure | Today | Bar |
|---|---|---|---|
| **Zero-edit is the common case** | Share of rendered Demos with 0 Steps changed from the planner's Plan | Measured by `stats`; n = 1 so far (not a result) | ≥ 50 % at v2.0, ≥ 70 % later; ≤ 1 edit stays the publish gate |
| **Faster than the diff** | Wall time from `diff2demo <PR>` to a rendered Demo, 5-Step change | Render of a 68.6 s Demo: 123 s idle (1.79× its length), 145 s under load; PR input not built | ≤ 3 min on an M-series Mac; render ≤ 1.5× Demo length |
| **Install is instant** | `install.sh` to first `doctor` pass, clean Linux and macOS | Script tested against a local server; no real release, no clean machine | ≤ 10 s plus `setup` downloads with progress |
| **Stranger success** | Non-engineers reaching a rendered Demo unaided | Untested | 5 of 5 |
| **Demos stay true** | A Demo re-filmed after a new push re-films only Steps whose Fingerprint changed | Not built | ≥ 80 % of Steps reused on a typical follow-up commit |
| **Never lies** | Demos shipped that narrate a frozen or wrong screen | Gated by rehearsal | 0, tracked as a ledger field, any occurrence is a release blocker |

Two bets sit behind the middle rows and are not yet in Next:

- **Living Demo (incremental re-film).** One Take per Step ([ADR 0008](./adr/0008-steps-filmed-one-take-each.md)) and Fingerprints already say which Steps a change touched. A push to the PR re-films those Steps only and re-renders. The Demo stops being a snapshot and tracks the PR. Done when a one-line UI change re-films one Step and the ledger shows it. Kill signal: Fingerprint false-negatives (a changed Step reused) above 2 % of reused Steps; then re-film everything and keep Fingerprints for Repair only.
- **Plan as regression artifact.** The committed Plan plus Fingerprints is a reviewable description of a user flow. `diff2demo check` rehearses it without filming and exits non-zero when a Step no longer matches the screen. This is the same rehearsal gate ([ADR 0005](./adr/0005-rehearsal-gates-recording.md)) run in CI, with no new engine. Kill signal: if authors do not commit Plans, drop it.

Order of work does not change: v1.0 proof first. These two start only after the ledger exists, because without it we cannot tell whether either moved the numbers.

## Horizons

### Now: v1.0, the Rust release (finish what the goal promised)

Exit criteria, all required. Status as of 2026-11-20, macOS arm64:

| # | Criterion | Status | Evidence / what is left |
|---|---|---|---|
| 1 | **Parity proven.** The Rust build passes the dogfood checks the ROADMAP lists for M1–M2.2, driven by a real browser, including Film, Render, Teach, Replay, Pick and Repair | **Mostly done** | `diff2demo studio` served the embedded wasm UI to a real browser against `examples/demo-app`: Blank Demo, Live Page with a hand sign-in, Auth Profile save, Start Point, Teach (goto, click, wait-until, Enter), the off-the-Plan banner (*Add "Go to /" first*, *Replay to here*), Draft Narration (claude-code), Plan from a Brief (OpenRouter), Film every Step, Film 1 Step after a Narration edit, Render, Outputs (valid 1920×1080 H.264 + AAC MP4), Pick, Replay, and a Repair (a stale selector, the planner proposed the right one, accepted, filmed). **Not driven in a browser:** From commits planning, Storyboard, rejecting a Repair, signing in through the Studio's login window, the git controls, cancelling a job. Linux and macOS x64 not run |
| 2 | **Three platforms green in CI** | **Written, not run** | `.github/workflows/rust.yml` now builds each platform, runs `scripts/smoke.sh` in a fresh user directory, and attaches the binary, checksum and `metrics-<platform>.json`; the smoke test passes on macOS arm64 with a copy of a populated user directory (a clean-machine `setup --yes` was not run). No Actions run has happened; the `macos-15-intel` runner label is unconfirmed. If it does not exist, declare `darwin-x64` unsupported |
| 3 | **TypeScript deleted** | **Done** | `packages/`, `package.json`, `package-lock.json`, `tsconfig.json` and the old JS demo app removed from the tree; preserved at git tag `ts-final` (local; push it with the branch). Untracked build leftovers (`node_modules/`, `packages/studio/dist`, `packages/studio/.impeccable`) are still on the author's disk |
| 4 | **Size and speed recorded** | **Done (baseline)** | Binary 2,001,360 bytes with the ledger (1,967,888 before it; +33,472, 1.7 %). Render of a 68.6 s Demo: **122.8 s wall on an idle M5 (filming 89.7 s), 1.79× its length, 107 s per Demo minute**. The same Demo took 145.2 s (2.1×) while the machine was loaded (load average 10–12), so load cost about 16 %. Still above the 1.5× target; filming alone is 1.31×, and real-time capture sets a floor of 1.0×. The ledger needs per-phase timings (narration, app start, join) to explain the other 33 s. Use idle-machine numbers as the baseline |
| 5 | **First hosted planner run live** | **Done, with a finding** | OpenRouter (default model `meta/muse-spark-1.3-contributor`) planned a 4-Step Demo from a Brief and proposed a correct Repair, both in the Studio; the CLI planned from a Brief twice more. One of five planner runs failed halfway with an upstream `HTTP 404 model_not_found` and recovered on re-run, so a hosted provider needs a bounded retry before Repair rates mean anything. Anthropic and OpenAI-compatible: still wire-format only |
| 6 | **Run ledger and `stats`** | **Done** | `<userDir>/ledger.jsonl`, `diff2demo stats [--json]`; written by the CLI and by Studio plan, film and render jobs. Verified: a Studio Demo planned by OpenRouter and rendered with no edits counted `editedSteps: 0`; after one Narration edit it counted 1; a Repair that was accepted counted in `repairNeeded`/`repairRecovered` |
| 7 | **ROADMAP corrected** | **Done** | *Release* now describes the Rust binary, `setup`, `doctor`, the smoke test, metrics, the ledger and `install.sh` |

### Next: trust and reach (v1.1–v1.3)

Ordered by how much each raises the north star per unit of work.

| # | Bet | Audience | Why now | Done when | Kill / pivot signal |
|---|---|---|---|---|---|
| 1 | **Repair quality** | both | Every failed Step is a lost Demo. Repair is the product's moat, and its current success rate is unknown | `stats` shows Repair success per provider; ≥ 70 % of failed Steps recover without the author | Below 40 % after prompt work: make Teach the primary path and demote the planner to a first draft |
| 2 | **Studio for anyone: first Demo without a terminal** | Studio | A public product's first user is not the author of the diff. Today `setup`, `planner` and `doctor` are CLI-only, and a Project needs a repository | Open the Studio, fix every `doctor` failure from a *Setup* screen (download pieces with progress, choose and test a planner, paste a key), point at a running app by URL, write a Brief, get a Plan, film, render. No git, no config file, no selector shown by default | Five-person stranger test (see v2.0) fails on the same step twice: redesign that step before anything else ships |
| 3 | **Studio vocabulary and recovery in plain language** | Studio | "Fingerprint", "Take", "Repair", "Stage" are our words, not theirs. Errors must say what to do next | Every Studio string passes a plain-language review; each failure state offers one button that fixes or retries; the Plan is read as sentences ("Click the **Save** button"), never JSON | — |
| 4 | **Planner reads more than the start page** (Brief) | Studio | Briefs are the entry for people who did not write the diff; one page is too narrow | Planner opens linked pages through the same Live Page engine | — |
| 5 | **PR/MR URL input** (M3) | CLI, engineers | The engineer's job is "a PR with a demo"; without a URL input they must check out the branch first | GitHub URL → worktree → Demo, worktree removed | If the worktree's `start` command fails more than it works, ship PR input only for projects with a green `doctor` |
| 6 | **Performance** | both | Filming a Demo takes several times its length, and size and speed are priorities | Render wall time per Demo minute is measured in the ledger and falls release over release; target ≤ 1.5× the Demo's length on an M-series Mac | Plateau above 2×: profile encoding and the Take replay before adding any feature |
| 7 | **Stages** (M3) | both | Non-visitable surfaces (embedded widgets, modals behind state) are where hand-recording loses most time | A Stage proposed, reviewed and committed produces a Demo; Storybook URLs work with no authoring | If under 3 real users need one in a quarter, defer |
| 8 | **Voice quality and languages** | both | The narration is what a viewer notices first, and Kokoro's English-only default limits who can use us | A second language documented; `voices` lists installable voices per language | — |

### Public release (v2.0)

Decided: the repository goes public under Apache-2.0. Gate, all required:

1. North star ≥ 80 % on the ledger over at least 30 Demos from at least 3 different projects, not only our own.
2. **Install needs nothing private.** Release assets on a public release, `install.sh` that uses `curl` and a checksum, no `gh`, no token. `doctor` and `setup` work from a clean machine.
3. **Signed and notarized** macOS builds (Developer ID); Linux assets with checksums. Windows through WSL stays documented.
4. **No organization-specific text anywhere:** code, ADRs, examples, git history (audit before the flip; rewrite history only if a secret or customer name is found). Default planner and voice have a non-proprietary option documented first (Ollama, Kokoro).
5. `LICENSE`, `NOTICE`, `CONTRIBUTING.md`, `SECURITY.md`, issue templates, a stable `doctor --json` shape for bug reports. A third-party license check for every dependency, including the downloaded ones (ONNX Runtime, Kokoro model, Chrome for Testing, ffmpeg static builds) with their licenses shown by `setup`.
6. **The Studio onboarding passes a stranger test:** five people who are not engineers and have not seen the product reach a rendered Demo, unaided, from a Brief (see bet 2).

### Later (decided, not scheduled)

- **GitHub Action and PR comment** (engineers): headless render on same-repo PRs, one comment with Preview and Plan; optional bucket storage for permanent links. Ships after v1.x trust metrics are met, because a bot posting broken Demos on PRs costs us credibility we cannot buy back.
- **Theming and brand**: intro and outro cards, captions style, logos. Only after publishable-with-one-edit is the common case; polish on unreliable output is wasted.
- **Living Demo and `check`** (see *Greatness bar*): after v1.0 ledger data exists and Repair meets its bet-1 target.

### Never (unless the charter is revised)

Hosted rendering · a timeline editor · telemetry · recording desktop apps · scoring or ranking authors' Demos.

## Principles for deciding

1. **Reliability over reach.** A Demo that is correct on one stack beats one that is plausible on five. New input or provider ships only with a live verification, not just wire-format tests.
2. **Size and speed are features.** Both are measured every release and neither may regress unexplained (decision 4). A feature that adds more than ~50 KB or slows a render needs a sentence in its PR defending it. Prefer fetching a prerequisite in `setup` over bundling it.
3. **Prerequisites are checked, not assumed.** Anything external is in `doctor` with an exact fix; if a new feature adds a dependency and no check, it is not done.
4. **The author stays in control.** The planner proposes; Plan, Narration and Repairs are visible and editable before anything is filmed or accepted. No silent rewrites.
5. **Same behavior in CLI and Studio.** The Studio is a front end on the engine, not a second product.
6. **Secrets never leave the user directory.** Keys, Auth Profiles, Takes. No exceptions for convenience.

## Risks, in order of likelihood × damage

| Risk | Mitigation |
|---|---|
| **We ship v1.0 claims we have not measured** (platforms, planners, speed, size) | The v1.0 exit criteria above are the answer; ship late rather than ship claims |
| **The planner is the quality ceiling** and our default is a vendor CLI | Repair metrics per provider; at least two providers live-verified before v1.0; keep the loop (ADR 0002) provider-neutral |
| **Chrome/CDP drift** breaks recording silently | Pin and test against Chrome stable and the oldest version `doctor` accepts; run the smoke test on a schedule, not only on tags |
| **`espeak-ng` and `curl` as external dependencies** break first-run on minimal machines | `doctor` already names them; measure first-run time (bet 6); consider replacing `espeak-ng` if it is the top first-run failure |
| **Single maintainer / bus factor** on a hand-rolled wasm UI and CDP stack | Keep the crate seams (the `Engine` trait, `d2d-cdp`), keep the ADRs current, keep tests deterministic |
| **Demo realism**: viewers distrust a synthetic voice | Offer provider seams (OpenAI, ElevenLabs, `say`) and measure whether authors switch from the default |

## Decisions taken (owner, 2026-11-18)

| # | Decision | Consequence in this charter |
|---|---|---|
| 1 | **Public release is the goal.** | Apache-2.0 from a public repository; release assets downloadable without `gh` or a token; signed and notarized macOS builds; no organization-specific default; docs written for strangers. See *Public release* under Horizons. |
| 2 | **Two surfaces, two audiences.** PR/MR input and the CI Action are for engineers. The Studio is for anyone: a PM, designer, QA or support engineer who never opened a terminal or read a diff. | The Studio must reach a first Demo without git, a config file, selectors or JSON. Briefs, Blank Demos, Teach, Pick and plain-language Steps are the primary path, not the fallback. Engineer features never add a required step to the Studio path. |
| 3 | **The run ledger and `diff2demo stats` are approved.** | Built for v1.0 as specified under *North star*. Local only, no network, deleting the file clears it. |
| 4 | **No hard size constraint; performance and size are prioritized.** | Size and render time are tracked budgets, not a build-breaking gate. Every release records both; CI reports the change against the last release and requires a written justification in the PR for a regression above 10 %. Where a feature trades size against speed, speed on the author's machine wins up to roughly 2× the current size; beyond that, ask. |

## How this charter is kept

Reviewed at each release. A bet that misses its kill signal is dropped in the next revision, with a line saying so. A feature not traceable to a row above or to the north star is a question for the owner before it is built.
