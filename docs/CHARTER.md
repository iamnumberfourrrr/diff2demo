# diff2demo product charter

Owner's view of where the product goes and why. Vocabulary: [GLOSSARY.md](../GLOSSARY.md). Shipped scope and per-milestone acceptance: [ROADMAP.md](./ROADMAP.md). Decisions: [docs/adr](./adr). This document sets direction and priority; where it and the ROADMAP disagree on *what comes next*, this one wins and the ROADMAP is updated.

## One line

**A pull request that carries its own demo, made on the author's machine in the time it takes to read the diff.**

## Who and what job

| | |
|---|---|
| **User** | The developer who opened the Change. Not a video editor, not a QA engineer, not a marketer. |
| **Job** | Show a reviewer, a PM, or a customer-facing team what changed in a web product, with the author's effort measured in minutes and edits in single digits. |
| **Alternative today** | Record a screen by hand, stumble, re-record, add a voice-over nobody likes, or skip the demo and write "see screenshots". |

## Why we win

Four properties, each one a decision already taken. Each is a reason to say no to a feature that erodes it.

1. **Local.** Code, credentials, Takes and Demos never leave the machine; the only network calls are the planner and voice providers the author chose ([ADR 0003](./adr/0003-local-studio-no-hosted-service.md), no telemetry). Teams that cannot send an unreleased UI to a SaaS can use us.
2. **Small and boring to install.** One executable (1.95 MB with the Studio UI; the Node build was 101 MB). Size is a feature the competition cannot copy without a rewrite, and it is what makes "install it in CI in two seconds" and "ship it to every laptop" real ([ADR 0012](./adr/0012-rewrite-in-rust-for-the-smallest-binary.md)).
3. **Honest output.** A Step that cannot be filmed produces no Demo and a report, never a Demo that narrates a frozen screen ([ADR 0005](./adr/0005-rehearsal-gates-recording.md), [0008](./adr/0008-steps-filmed-one-take-each.md)). Repair and Fingerprints make that bar reachable.
4. **Editable at the Step.** One Take per Step means a wrong sentence costs one Step's filming, not the whole video. The Plan is a committed, reviewable file.

## What we are not

Hosted service · telemetry · native desktop, mobile or terminal surfaces · timeline video editing · native Windows · preview-deployment Target Apps. These stay out of scope until this charter is revised. The most tempting one is a hosted tier; it breaks properties 1 and 2 and would need its own product.

## Where we are (2026-11)

| Area | State | Evidence gap |
|---|---|---|
| Engine, Takes, Repair, outputs | Rust rewrite on branch `rust-rewrite`; CLI, Studio server, wasm UI, Kokoro voice, CDP recorder, `doctor`, `setup`, `voices`, `planner` | End-to-end verified by hand on macOS arm64 against `examples/demo-app` only |
| Studio (Film, Render, Teach, Replay, Pick) | Ported | Never exercised in a browser against the Rust server |
| Planner providers | claude-code run live; Anthropic, OpenAI-compatible, OpenRouter verified on the wire only | No valid hosted key has run a real plan |
| Release pipeline, CI, `install.sh` | Written | Never run |
| Platforms | macOS arm64 | Linux x64/arm64, macOS x64 unverified |
| Old TypeScript | Still in the tree as the behavioural spec | Must be deleted for the rewrite to be done |
| North star | Defined | **Not measured.** There is no run history, so we cannot say whether the product works better this month than last |

The product is feature-complete for its first audience and unproven in three ways: on other platforms, with other planners, and against the north star. The next quarter is about proof, not features.

## North star, made measurable

*Share of Demos publishable with at most one manual edit.* Today it is judged by eye. Proposal, no telemetry needed:

- Keep a **local run ledger** in `<userDir>` (append-only JSONL, one line per `plan`/`render`): provider, Step count, Repairs, Steps the author edited between the planned Plan and the one finally rendered, filming time, outcome (rendered, failed Step N, abandoned).
- `diff2demo stats` prints the north star and its parts from that file. The author can paste the output into an issue if they choose. Nothing is sent anywhere.
- A Demo counts as *publishable* when it rendered and ≤ 1 Step differs from the planner's Plan. Edit distance is a proxy for "the author still thought it was good enough to ship", and is the only version that can be computed without asking anyone.

Target: ≥ 60 % of rendered Demos at ≤ 1 edit on the dogfood set by v1.0; ≥ 80 % by public release. These are starting guesses; set them after two weeks of ledger data and write the real numbers here.

## Horizons

### Now: v1.0, the Rust release (finish what the goal promised)

Exit criteria, all required:

1. **Parity proven.** The Rust build passes the dogfood checks the ROADMAP lists for M1–M2.2 on `sample-app` and on the Studio itself, driven by a real browser, including Film, Render, Teach, Replay, Pick and Repair.
2. **Three platforms green in CI.** `darwin-arm64`, `linux-x64`, `linux-arm64` run the release smoke test; `darwin-x64` if a runner is available, otherwise declared unsupported in the README.
3. **TypeScript deleted.** `packages/*`, `package.json`, `package-lock.json`, `tsconfig.json`, `node_modules` references. No second implementation.
4. **Size gate in CI.** A budget on the release binary (start at 2.5 MB, fail the build above it). Size is the product; it needs a test like any other property.
5. **First hosted planner run live.** One real Anthropic or OpenRouter plan before we claim "planner seam" in the README. `diff2demo planner` already tests with a real request.
6. **Run ledger and `stats`** (above), so the numbers on this page start accumulating at v1.0.
7. **ROADMAP corrected.** Its *Release* section still describes a 101 MB Bun binary and a voice pack; ADR 0011 and 0012 supersede that.

### Next: trust and reach (v1.1–v1.3)

Ordered by how much each raises the north star per unit of work.

| # | Bet | Why now | Done when | Kill / pivot signal |
|---|---|---|---|---|
| 1 | **Repair quality** | Every failed Step is a lost Demo. Repair is the product's moat, and its current success rate is unknown | `stats` shows Repair success per provider; ≥ 70 % of failed Steps recover without the author | Below 40 % after prompt work: make Teach the primary path and demote the planner to a first draft |
| 2 | **PR/MR URL input** (M3) | The job is "a PR with a demo". Without a URL input the author must check out the branch first | GitHub URL → worktree → Demo, worktree removed | If setup of the worktree's `start` command fails more than it works, ship PR input only for projects with a green `doctor` |
| 3 | **Planner reads more than the start page** (Brief) | Briefs are the entry for people who did not write the diff; one page is too narrow | Planner opens linked pages through the same Live Page engine | — |
| 4 | **Stages** (M3) | Non-visitable surfaces (embedded widgets, modals behind state) are where hand-recording loses most time | A Stage proposed, reviewed and committed produces a Demo; Storybook URLs work with no authoring | If under 3 real users need one in a quarter, defer |
| 5 | **Voice quality** | The narration is what a viewer notices first, and Kokoro's English-only default limits who can use us | A second language pack documented; `voices` lists installable voices per language | — |
| 6 | **First-run time** | A product that takes 20 minutes to set up gets uninstalled | `setup` + `planner` + first `render` on a clean machine under 5 minutes of the author's attention, measured | Over 10 minutes: automate `espeak-ng` install, or replace its dependency |

### Later (decided, not scheduled)

- **GitHub Action and PR comment**: headless render on same-repo PRs, one comment with Preview and Plan; optional bucket storage for permanent links. Ships when v1.x trust metrics are met, because a bot posting broken Demos on PRs costs us credibility we cannot buy back.
- **Public release under Apache-2.0**: when the north star ≥ 80 %, Developer ID signing and notarization are in place, and no Anthropic, OpenAI or organization-specific default remains. The license flip is the easy part; the support burden is the real cost.
- **Theming and brand**: intro and outro cards, captions style, logos. Only after publishable-with-one-edit is the common case; polish on unreliable output is wasted.

### Never (unless the charter is revised)

Hosted rendering · a timeline editor · telemetry · recording desktop apps · scoring or ranking authors' Demos.

## Principles for deciding

1. **Reliability over reach.** A Demo that is correct on one stack beats one that is plausible on five. New input or provider ships only with a live verification, not just wire-format tests.
2. **Every byte earns its place.** A feature that adds more than ~50 KB needs a sentence in its PR defending it. Prefer fetching a prerequisite in `setup` over bundling it.
3. **Prerequisites are checked, not assumed.** Anything external is in `doctor` with an exact fix; if a new feature adds a dependency and no check, it is not done.
4. **The author stays in control.** The planner proposes; Plan, Narration and Repairs are visible and editable before anything is filmed or accepted. No silent rewrites.
5. **Same behavior in CLI and Studio.** The Studio is a front end on the engine, not a second product.
6. **Secrets never leave the user directory.** Keys, Auth Profiles, Takes. No exceptions for convenience.

## Risks, in order of likelihood × damage

| Risk | Mitigation |
|---|---|
| **We ship v1.0 claims we have not measured** (platforms, planners, size) | The v1.0 exit criteria above are the answer; ship late rather than ship claims |
| **The planner is the quality ceiling** and our default is a vendor CLI | Repair metrics per provider; at least two providers live-verified before v1.0; keep the loop (ADR 0002) provider-neutral |
| **Chrome/CDP drift** breaks recording silently | Pin and test against Chrome stable and the oldest version `doctor` accepts; run the smoke test on a schedule, not only on tags |
| **`espeak-ng` and `curl` as external dependencies** break first-run on minimal machines | `doctor` already names them; measure first-run time (bet 6); consider replacing `espeak-ng` if it is the top first-run failure |
| **Single maintainer / bus factor** on a hand-rolled wasm UI and CDP stack | Keep the crate seams (the `Engine` trait, `d2d-cdp`), keep the ADRs current, keep tests deterministic |
| **Demo realism**: viewers distrust a synthetic voice | Offer provider seams (OpenAI, ElevenLabs, `say`) and measure whether authors switch from the default |

## Decisions I need from the owner

1. **Is a public release the goal, or a permanent internal tool?** This changes how much we invest in signing, support docs and provider breadth. Default assumption: public, as the ROADMAP says.
2. **Who is the second user?** Everything above optimizes for the author. If the next user is a PM or QA engineer who did not write the diff, Briefs and Stages move above PR input.
3. **Accept the run ledger?** It is local-only and opt-out by deleting a file, but it is the first history the product keeps. Approve before it is built.
4. **Size budget.** 2.5 MB is a guess with margin over today's 1.95 MB. Decide whether the budget is a hard gate or a trend line.

## How this charter is kept

Reviewed at each release. A bet that misses its kill signal is dropped in the next revision, with a line saying so. A feature not traceable to a row above or to the north star is a question for the owner before it is built.
