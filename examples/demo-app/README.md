# Acme Tasks: a Target App for trying the Live Page

A small signed-in web app with no dependencies. Its pages refuse to be framed (`X-Frame-Options: DENY`), so the Studio can show them only through the Live Page.

## Start

Once, from the diff2demo repository root:

```bash
scripts/release.sh              # builds the Studio UI and target/release/diff2demo
cargo build --release -p demo-app
target/release/diff2demo setup  # Chrome, ffmpeg and the voice, downloaded once
```

Then, from the repository root:

```bash
target/release/diff2demo studio examples/demo-app
```

1. The Studio opens at `http://127.0.0.1:4545/` with the **demo-app** Project already registered and configured (`diff2demo.config.json` here).
2. On its card, under **Blank Demo**, type a title and press *Create Blank Demo*. The Demo opens and its Live Page starts Acme Tasks for you (`cargo run -q -p demo-app`, port 4610). The first time takes a few seconds.
3. On the Live Page, sign in with any email and password.
4. In the **Start Point** (top of the Step pane), *Save the sign-in as* `acme`, then press *Start*.
5. Turn on **Teach** and use the app, or press **Pick** and click an element. The Actions appear in Step 1 of the Step pane.

The Studio stops Acme Tasks when it stops. To look at the app on its own, run `cargo run -q -p demo-app` in this folder and open `http://127.0.0.1:4610/`. If port 4610 is taken, change both `url` and `start` in `diff2demo.config.json`, e.g. `"start": "PORT=4620 cargo run -q -p demo-app"`.

*Draft Narration* needs a planner (an API key in `.env`, or `claude` on PATH). Filming and voice previews use the local voice, which downloads about 90 MB the first time.

## Plan a Demo automatically

This folder sits inside the diff2demo repository, and the Studio treats it as its own project: its **Changes** list shows only the commits that touch `examples/demo-app/`, and first, any work here not yet committed. No commit is needed:

- **From uncommitted changes:** edit the app (for example add a "Hide done" checkbox on the Tasks page), tick **Uncommitted changes** under **Changes**, optionally add a hint, and press *Plan Demo from uncommitted changes*. The planner reads the diff and writes the Steps, Narration and a sign-in Setup.
- **From a Brief:** under *Plan from a Brief*, write what to show (for example "Sign in, add a task, then drag it to Doing on the board") and press *Plan Demo from the Brief*. The planner opens the app's start page as it is now and writes the Steps from it.
- **From a commit:** tick one or more commits instead.

The Live Page then shows the planned Demo, ready to check, film and render. Planning needs the same planner as *Draft Narration*.

## Data

Sign in with any email and password. The data lives in memory: visit `/reset` (or restart) to start over. To start every Demo from the same data, give it the Setup Action `{ "action": "goto", "path": "/reset" }`.

The Rust port matches the Node original except for two known differences: a `PUT /api/profile` body with extra keys returns them in sorted order rather than the order sent, and a malformed JSON body reports a different parse-error message.

## What to try

| Page | Try | Exercises |
|---|---|---|
| `/login` | Sign in on the Live Page, then *Save the sign-in as* on the Start Point | Auth Profile from the Live Page; a new Live Page opens already signed in |
| `/tasks` | Teach: search, choose a Status, *Run report*, then *Download CSV* | `fill`, `select` through the Studio's option menu, and the automatic *Wait until* before Download (the report takes 2.5 s) |
| `/tasks` | Teach: type a task and press Enter, tick a checkbox, *Delete* then *Cancel* or Escape | `press Enter` in a field, clicks on checkboxes, a modal dialog |
| `/tasks` | Pick the search box → *Type into it…* | Pick verbs on a text field |
| Dashboard | Pick *Refresh* inside the Usage widget | An element inside an iframe (`#usage >>> #refresh`) |
| Dashboard | Pick the ⓘ icon → *Point at it* | `hover` showing a tooltip |
| Dashboard | Click *Open Help in a new tab* | A popup opens in the Live Page itself, as filming would |
| `/board` | Pick a card → *Drag it to…*, then click another column | `drag` with a drop target |
| Any page | Ctrl/Cmd+K, type "board", Enter (with Teach on) | A shortcut taught as `press`, then Enter and the navigation |
| `/settings` | Type into *Bio* | A contenteditable field taught as one `fill` |
| `/settings` | Switch to *Notifications*, then Pick the Digest day | Off the Plan **not** noticed: the tab changes without changing the URL (a known limit) |
| `/changelog` | Scroll to the bottom, Pick "You reached the first release" → *Highlight it* | Filming scrolls to an element by itself; scrolling is not taught |
| Any page | Browse elsewhere by hand, then Pick | *The Live Page is off the Plan* with *Add "Go to" first* and *Replay to here* |

Then, in the Step pane: *Pick on page* on an existing Action, *Next Step* while teaching, *Replay to Step N*, *Draft Narration* (needs a planner), and *Film this Step*: the Live Page shows *Filming…* until the Take is done.
