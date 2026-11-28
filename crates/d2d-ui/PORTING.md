# Porting the Studio UI to d2d-ui

The TS Studio is the spec. It was deleted from the working tree at the v1.0 cut and lives at the git tag `ts-final`:
`git show ts-final:packages/studio/src/<file>`. Paths below are relative to `packages/studio/src/` at that tag.
Port a file by reading it, then writing the Rust module it maps to in the table below. Keep the behaviour, the edge
cases and the wording.

## Procedure for one screen or component

1. Read the TS file and every TS file it imports from `api/`, `lib/` and `components/`.
2. List what it reads from the store (`api/store.ts` state) and which endpoints it calls (`api/client.ts`). Port
   missing client functions and store setters first (`api/client.rs`, `api/store.rs`). Both are already complete.
3. Create the module and register it (recipes below).
4. Match class names and markup to the TS JSX, and the copied CSS in `assets/css/`. Keep the doc comment's first line
   as `Port of \`packages/studio/src/...\``.
5. Put pure logic (formatting, state transitions, parsing) in a function with a `#[cfg(test)]` test. Browser-only code
   is checked in the browser.
6. Verify: `cargo test -p d2d-ui`, `cargo check -p d2d-ui --target wasm32-unknown-unknown`, `scripts/build-ui.sh`, then
   the browser check in README.md.
7. Update the row in the table below (status and Rust module).

## Registration lines

Every new module is registered in exactly one place. These are the exact lines.

| What | Where | Line |
|---|---|---|
| Component | `src/components/mod.rs` | `pub mod <snake_name>;` |
| Live Page components (new folder) | `src/components/mod.rs` | `pub mod live;` (then `src/components/live/mod.rs` with `pub mod stage;` etc.) |
| Screen | `src/screens/mod.rs` | `pub mod <name>;` |
| Screen route | `src/screens/mod.rs`, `screens::view` | `Route::<Variant> { .. } => <name>::view(..),` |
| Route | `src/router.rs` | a `Route` variant, a branch in `parse_route`, a `<x>_href` helper |
| Support state (`lib/`) | `src/support/mod.rs` | `pub mod <name>;` |
| Icon | `src/ui/icon_data.rs` | `Icon` variant and a `body` arm |
| Client call | `src/api/client.rs` | `pub async fn <name>(...) -> Res<T>` |
| Stylesheet | `scripts/build-ui.sh` | add to the `mincss` argument list (after existing files) |

`screens/projects.rs` and `screens/demo.rs` are placeholders (they render the shared top bar and a "not ported yet"
notice). Replace the body; keep the `view` signature.

## Shared pieces already in place

- `components::top_bar::top_bar(Active, demo_id, crumb, actions)` renders the header and Demo tabs. Screens call it.
- `components::project_sidebar::project_sidebar()` is the sidebar, rendered by `app.rs`.
- `components::badge_class(extra)` for `.badge` class lists.
- `format::*` for relative times, sizes, state labels and tones (`state_tone`, `job_state_label`, ...).
- `ui::icons::icon(Icon, size)` for every icon the TS imports (all 43 are in `icon_data.rs`).
- `dom::E` builder; `rt` reactive primitives; see README.md "Dom builder cheat sheet".

## TS to Rust map

Lines are the TS line counts (`wc -l`). Status: **done** (ported, behaviour checked), **partial** (some of the file
ported), **placeholder** (a Rust module exists but renders a notice), **to port**, **copied** (asset identical to the
TS file), **n/a** (no Rust equivalent needed).

Paths are relative to `packages/studio/src/`. Planned Rust names for components not yet ported are suggestions.

| TS file | Lines | Rust module | Status |
|---|---:|---|---|
| `App.tsx` | 47 | `src/app.rs` | done |
| `main.tsx` | 20 | `src/app.rs` (`start`) | done |
| `router.ts` | 30 | `src/router.rs` | done |
| `vite-env.d.ts` | 1 | none (Vite typings) | n/a |
| `api/client.ts` | 152 | `src/api/client.rs` | done (every endpoint; `decode` tested) |
| `api/planEditor.ts` | 92 | `src/api/plan_editor.rs` | done (`PlanEditor`, `use_plan_editor`) |
| `api/store.ts` | 284 | `src/api/store.rs` | done (state, SSE, resync, live refcount) |
| `components/ActionFields.tsx` | 214 | `src/components/action_fields.rs` | done |
| `components/ActionList.tsx` | 116 | `src/components/action_list.rs` | done (removing a row rebuilds the rows, so focus is lost) |
| `components/AuthProfiles.tsx` | 126 | `src/components/auth_profiles.rs` | done |
| `components/ChangeList.tsx` | 169 | `src/components/change_list.rs` | done |
| `components/ConfigEditor.tsx` | 369 | `src/components/config_editor.rs` | done |
| `components/DemoBoard.tsx` | 70 | `src/components/demo_board.rs` | done |
| `components/DemoTabs.tsx` | 40 | `src/components/demo_tabs.rs` | done |
| `components/Fields.tsx` | 64 | `src/components/fields.rs` | done |
| `components/FrameGrid.tsx` | 116 | `src/components/frame_grid.rs` (sheet and shot marks from `components/marks.rs`) | done |
| `components/GitControls.tsx` | 100 | `src/components/git_controls.rs` | done |
| `components/GuideShot.tsx` | 63 | `src/components/guide_shot.rs` | done |
| `components/LivePagesIndicator.tsx` | 131 | `src/components/live_pages.rs` | done |
| `components/LogoMark.tsx` | 13 | `src/components/logo_mark.rs` | done |
| `components/Marks.tsx` | 101 | `src/components/marks.rs` | done |
| `components/NewDemo.tsx` | 131 | `src/components/new_demo.rs` | done |
| `components/OutputsTab.tsx` | 110 | `src/components/outputs_tab.rs` | done |
| `components/ProjectSettings.tsx` | 88 | `src/components/project_settings.rs` | done |
| `components/ProjectSidebar.tsx` | 77 | `src/components/project_sidebar.rs` | done |
| `components/ProjectWorkspace.tsx` | 51 | `src/components/project_workspace.rs` | done |
| `components/RepairCard.tsx` | 84 | `src/components/repair_card.rs` | done (`None` when there is no Repair to decide) |
| `components/StartPoint.tsx` | 116 | `src/components/start_point.rs` | done (native `select`; state in `PaneState`) |
| `components/StepDetail.tsx` | 196 | `src/components/step_detail.rs` | done |
| `components/StepPane.tsx` | 203 | `src/components/step_pane.rs` | done (closing-panel animation not replicated: the CSS has none) |
| `components/ThemeToggle.tsx` | 18 | `src/components/theme_toggle.rs` | done |
| `components/TopBar.tsx` | 169 | `src/components/top_bar.rs`; Jobs button and popover (`JobsIndicator`, `JobRow`) in `src/components/jobs.rs` | done |
| `components/live/LiveStage.tsx` | 373 | `src/components/live/stage.rs` (`live_stage`, `Retarget`) | done (browser-verified: stream, pick, menus, off-plan and teach banners) |
| `components/live/LiveSurface.tsx` | 173 | `src/components/live/surface.rs` | done (`live_surface`) |
| `components/live/LiveToolbar.tsx` | 107 | `src/components/live/toolbar.rs` | done (Toggle/Toolbar as Rust ARIA, ADR 0010) |
| `components/live/OffPlanBanner.tsx` | 54 | `src/components/live/off_plan_banner.rs` | done |
| `components/live/PickMenus.tsx` | 157 | `src/components/live/pick_menus.rs` | done (menus live inside the frame, not the top layer) |
| `components/live/useLiveFrames.ts` | 77 | `src/components/live/frames.rs` | done (fetch-based multipart frames) |
| `components/live/useLiveInput.ts` | 52 | `src/components/live/input.rs` | done (rAF-batched input queue) |
| `lib/format.ts` | 75 | `src/format.rs` | done |
| `lib/liveSync.ts` | 71 | `src/support/live_sync.rs` | done |
| `lib/openDemos.ts` | 46 | `src/support/open_demos.rs` | done |
| `lib/plan.ts` | 250 | `src/support/plan.rs` | done |
| `lib/run.ts` | 59 | `src/support/run.rs` | done |
| `lib/stored.ts` | 14 | `src/support/stored.rs` | done |
| `lib/theme.ts` | 28 | `src/support/theme.rs` | done |
| `lib/usePopover.ts` | 26 | `src/support/popover.rs` | done |
| `screens/DemoScreen.tsx` | 310 | `src/screens/demo.rs`; Live Page is `live_stage` (UiLive), Step pane is `step_pane` (UiSteps); browser-verified | done |
| `screens/ProjectsScreen.tsx` | 115 | `src/screens/projects.rs` | done |
| `styles/base.css` | 247 | `assets/css/base.css` | copied (identical) |
| `styles/demo.css` | 668 | `assets/css/demo.css` | copied (identical) |
| `styles/live.css` | 125 | `assets/css/live.css` | copied (identical) |
| `styles/motion.css` | 137 | `assets/css/motion.css` | copied (identical) |
| `styles/projects.css` | 541 | `assets/css/projects.css` | copied (identical) |
| `styles/workspace.css` | 181 | `assets/css/workspace.css` | copied (identical) |

Outside `src/`: `packages/studio/index.html` (17 lines) maps to `crates/d2d-ui/index.html` (done, with the same theme
script). `packages/studio/shared/api.ts` maps to the `d2d-api` crate (done).

Totals (checked against `find packages/studio/src -type f`): 55 files. Done 16, copied 6 (CSS), n/a 1, placeholder 2, to port 30.
