# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Stack

React + Vite + TypeScript, built to static files and served on localhost by `diff2demo studio` (the same CLI that renders Demos). Engine and contracts live in `@diff2demo/core`.

## Users

The developer who opened a UI Change. They are at their own machine, usually right after finishing a feature or before opening a pull request, and want a narrated Demo of it with as little effort as possible. Polish matters less than speed.

## Product Purpose

diff2demo turns a Change (a git range, a group of commits, or a pull request) into a narrated, screen-recorded Demo of a web product: video with voice, captions and chapters, a short Preview, a written Guide, and a filming report. The Studio is where the developer reviews and corrects the Plan the planner wrote, films each Step into its own Take, sees which Step failed and how Repair fixed it, previews the voice, and renders.

Success: Demos publishable with at most one manual edit (the north star), so finding and fixing a failed Step must take seconds.

## Positioning

The Demo is planned from the code that changed, then proven against the running app before anything is filmed. A Step that fails is never filmed silently: it is fixed by its stored Fingerprint, or repaired by the planner with a visible before/after the developer accepts.

## Operating Context

- Runs locally: the Target App, its Auth Profiles, and the source code are on the developer's machine. No hosted service.
- Flow: choose a project (and branch) and a Change, Plan, edit Steps (one Narration line plus ordered Actions), film Steps into Takes (with Repair), preview the voice, render. Outputs land next to the chosen file path.
- Desktop browsers on macOS and Linux.
- Every Studio change ships with its own Demo, made by diff2demo (dogfooding).

## Capabilities and Constraints

- Vocabulary is fixed by `GLOSSARY.md` and binding in UI copy: Change, Brief, Hint, Target App, Stage, Auth Profile, Plan, Step, Action, Setup, Narration, Fingerprint, Take, Replay, Cut, Repair, Recording, Demo, Preview, Guide, Studio, Project.
- Plan v2 is the shared contract (`packages/core/src/plan/types.ts`). Actions: goto, click, hover, highlight, fill, select, press, scroll, drag, wait, waitUntil.
- Browser sources: launch, attach (the author's Chrome), remote. Voice providers: kokoro (default, local), say, openai, elevenlabs. Planner providers: openrouter (default, Muse Spark), anthropic, openai-compatible, claude-code.
- A failing Step is never filmed; each Step has its own Take (ADR 0008).
- Undecided: the Brief and PR-URL inputs and Stage proposals arrive in M3. The Studio must leave room for them without building them in M2.

## Brand Commitments

Name: diff2demo (lowercase). Logo: the mark in `src/components/LogoMark.tsx` (favicon `public/favicon.svg`) in DataXight's primary green (#80c149), with the wordmark's "2" in Accent Ink. That green is the Studio's accent (DESIGN.md); the Studio has light and dark themes.

## Evidence on Hand

Real data from M1 runs, usable as design material: `../../../output/m1-dogfood/`
- `priorities.plan.json`: 7 Steps planned from `sample-app`'s priority Change.
- `priorities.report.md`: an M1 report (from before Takes) with one failure and a Repair.
- `priorities.guide/`: per-Step screenshots.
- `priorities.mp4` and `priorities.preview.gif`.
- `mcp-widget-stage.*`: an MCP widget on its Stage.

There are no users, testimonials, or metrics; do not invent any.

## Product Principles

1. **Failures first.** What blocks a publishable Demo is the most visible thing on screen.
2. **The Plan is the document.** Every view edits or explains the same Plan; nothing hides state outside it.
3. **Show, then claim.** Prefer the real screenshot, frame, or voice clip over a description of it.
4. **One edit, not ten.** Every correction (selector, Narration, Repair) is reachable in a single action from where the problem is shown.
5. **Local and honest.** Never imply a cloud, an account, or data leaving the machine.

## Accessibility & Inclusion

Keyboard-operable editing and review (developers live on the keyboard); WCAG 2.2 AA contrast.
