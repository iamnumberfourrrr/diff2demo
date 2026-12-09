# A Plan can be made without the Live Page: shown, talked through, imported or rewritten

The Studio's hand-made path was the Live Page: the Target App streamed into the Studio, with Pick and Teach on top. It is the right tool for fixing one Step, but a slow way to make a whole Demo: the author works through a stream, one Step at a time, and pointing at elements is not how anyone naturally shows a product. The owner asked for ways to a Demo that do not depend on it (2026-12-09). Four were added, all ending in the same Plan v2 and the same filming ([ADR 0001](./0001-one-recording-engine.md), [ADR 0008](./0008-steps-filmed-one-take-each.md)).

## Decisions

- **Teach in a browser window, with no extension.** `diff2demo teach` and the Studio's *Show it in a browser* open a visible Chrome (or a tab in the author's own Chrome with the `attach` source) and watch it over CDP: a script added to every document reports what a hand does through a binding, and the Live Page's `Teacher` turns the reports into Actions. A browser extension would see the same events but is a second thing to install, review and keep in a store; the binary stays the only thing the author installs ([ADR 0011](./0011-single-binary-with-fetched-prerequisites.md)).
- **The author's clicks are never the film.** What was shown is written down as a Plan and filmed afterwards by the engine, so pauses, mistakes and the watching bar never reach the Demo, and a taught Demo is as repeatable as a planned one.
- **Steps are cut by the best signal there is:** what the author said (a Talk-through), else where they pressed *New Step*, else pauses and page changes.
- **A Talk-through's words are transcribed by an OpenAI-compatible endpoint the author chooses.** No speech model is bundled: Whisper would add hundreds of megabytes ([ADR 0012](./0012-rewrite-in-rust-for-the-smallest-binary.md)). `transcriber.baseUrl` points at a local server for authors whose audio must not leave the machine. ffmpeg, already a prerequisite, records the microphone.
- **Import reads, it does not run.** A Chrome Recorder export is mapped field by field. Playwright and Cypress tests are read as call chains (`page.getByRole(…).click()`, `cy.get(…).type(…)`), not executed: running them would need Node and the project's dependencies. What has no Action (uploads, custom helpers, values held in variables) is listed for the author instead of guessed.
- **A Rewrite goes through the planner and keeps what was not asked about.** The Plan is sent without Fingerprints; Actions that come back unchanged get theirs back, so untouched Steps keep their Takes. The planner cannot change the Plan's version or Platform.
- **A Brief's planner reads more than the start page** by following same-origin links breadth first (at most eight pages, two clicks deep, one page per URL shape). Only GET links are followed and links that read like sign-out or delete are skipped, so reading the app never changes it.

## Consequences

- Passwords typed while teaching land in the Plan as plain text. The author is told, and pointed at Auth Profiles.
- Import covers the common calls, not the languages: a test built on page objects or custom commands imports as a few Steps and a list of what was left out.
- Pages reached only by clicking a button (no link) are still invisible to a Brief's planner. Letting the planner click while planning is the next step if Briefs still guess.
- The Live Page stays for what it is best at: Pick, fixing one Step, and Replay.
