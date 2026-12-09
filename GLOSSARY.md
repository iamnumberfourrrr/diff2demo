# diff2demo

Turns a product change into a narrated screen-recorded walkthrough, for the developer who made the change.

## Inputs

**Change**:
A set of code differences that introduced a feature: a local git range or a hosted pull/merge request.
_Avoid_: Diff (when meaning the input as a whole), patch, commit

**Brief**:
A written description of what to show, used instead of a Change when there is no code difference to start from.
_Avoid_: Prompt, hint, script

**Hint**:
Optional extra direction from the author that steers planning alongside a Change or Brief.
_Avoid_: Brief, instructions

**Target App**:
The running product being demonstrated, reached at a base URL.
_Avoid_: App under test, site, host

**Platform**:
What a Plan is filmed on: `web` (a browser page, optionally as a phone), `android` or `ios` (an app on an emulator, simulator or device).
_Avoid_: Surface, target, OS

**Stage**:
A purpose-built page that hosts a surface which cannot be visited directly (an embedded widget, a component in isolation) so it can be demonstrated like a page.
_Avoid_: Harness, host page, fixture page, mock

**Auth Profile**:
A saved signed-in identity for a Target App, reused across recordings.
_Avoid_: Session, login, cookies

## Demo structure

**Plan**:
The editable script of a Demo: its title, where it starts, its Setup, and its ordered Steps.
_Avoid_: Script, storyboard, scenario

**Step**:
One Narration line together with the ordered Actions shown while it is spoken.
_Avoid_: Scene, shot, beat

**Action**:
A single interaction performed on the Target App, such as navigating, clicking, typing, or pointing at an element.
_Avoid_: Command, event, operation

**Fingerprint**:
The identifying traits of an Action's target element observed while filming, used to find it again when its selector no longer matches.
_Avoid_: Locator, signature, selector

**Setup**:
Actions run before filming begins to bring the Target App into the starting state; never narrated or shown.
_Avoid_: Pre-steps, fixtures, before-hook

**Start Point**:
Where a Demo begins and as whom: its start path and its Auth Profile, shared by the Live Page and filming.
_Avoid_: Setup (that is the unfilmed Actions), start screen, session setup

**Narration**:
The spoken text of a Step.
_Avoid_: Say, voiceover text, caption

## Production

**Take**:
One Step filmed on its own, paced to its Narration. A Step that fails while it is filmed gets no Take.
_Avoid_: Clip, segment, shot, rehearsal

**Replay**:
Performing the Setup and earlier Steps unfilmed, to bring the Target App to where a Take starts.
_Avoid_: Rehearsal, dry run, warm-up

**Cut**:
A wait left out of the video: the Target App keeps working while the viewer sees it jump ahead.
_Avoid_: Skip, trim, pause

**Repair**:
A revision of a failed Step (or the Setup) by the planner, using what was on the page when it failed.
_Avoid_: Self-healing, auto-fix, retry

**Recording**:
The silent video of a whole Plan: every Step's Take joined in order, with its per-Step timing.
_Avoid_: Capture, screencast

## Outputs

**Demo**:
The finished deliverable: a Recording combined with spoken Narration, captions, and one chapter per Step.
_Avoid_: Video, walkthrough, intro

**Preview**:
A short silent excerpt of a Demo that plays inline where full video cannot, such as a pull request comment.
_Avoid_: GIF, thumbnail, teaser

**Guide**:
A written, screenshot-per-Step rendition of a Demo for documentation.
_Avoid_: Docs, tutorial, walkthrough

## Tooling

**Studio**:
The local interface for creating, editing, previewing, and rendering Demos.
_Avoid_: Dashboard, editor, app

**Project**:
A repository registered with the Studio, together with its config, its Changes, and the Demos made from them.
_Avoid_: Repo (in the UI), workspace, app

**Live Page**:
The Target App open inside the Studio and driven by hand, in the same browser and signed-in identity that filming uses.
_Avoid_: Live view, preview, browser, session, iframe

**Pick**:
Choosing an element on the Live Page to be the target of an Action.
_Avoid_: Select, inspect, locate

**Teach**:
Writing what the author does by hand into Steps as Actions. On the Live Page it is a mode that fills the selected Step; in a browser window the author drives (`diff2demo teach`, *Show it in a browser*) it makes a whole Plan, which is then filmed cleanly.
_Avoid_: Record, capture, codegen

**Talk-through**:
A Teach in a browser window during which the author says what they are showing; each thing said becomes a Step and its Narration.
_Avoid_: Voice-over (that is the Narration audio), dictation, live narration

**Import**:
Making a Plan from a file the author already has: a Chrome DevTools Recorder export, a Playwright test or a Cypress test. Nothing is run.
_Avoid_: Convert, migrate, upload

**Rewrite**:
Changing a Plan by saying what to change ("skip Step 3"); the planner edits it, and Steps it leaves alone keep their Takes.
_Avoid_: Prompt edit, regenerate, re-plan (a Rewrite keeps what was not asked about)
