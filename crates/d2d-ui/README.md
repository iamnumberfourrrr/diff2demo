# d2d-ui

The Studio web UI, in Rust. It compiles to wasm32 and is hand-rolled on `web-sys`: no framework, no JS
runtime dependency, no bundler. `scripts/build-ui.sh` turns it into `dist/`, which `d2d-studio` embeds.

Porting status and the TS-to-Rust map are in [PORTING.md](PORTING.md). Sizes and build decisions are in
[SIZE.md](SIZE.md).

## Layout

```
src/
  lib.rs            crate root; `start` is the wasm entry (in app.rs)
  app.rs            page shell: skip link, reconnect bar, sidebar, routed <main>; `#[wasm_bindgen(start)] start`
  rt.rs             reactive runtime: Signal, effect, memo, batch, untrack, root, Scope, on_cleanup
  dom.rs            builder `E` over web-sys elements, listeners, keyed `region`, storage, by_id, now_ms
  router.rs         hash routes: `Route`, parse/href helpers, `route()` signal, `install()`
  format.rs         pure text helpers (relative times, byte/second sizes, state labels, tones)
  api/
    client.rs       typed HTTP calls, one function per endpoint (`projects()`, `record()`, `live_pick()`...)
    store.rs        the one place server state lives: `State`, `with_state`, `put_*`/`drop_*`, SSE connection
  components/       shell pieces: top_bar, jobs, live_pages, demo_tabs, project_sidebar, theme_toggle, logo_mark
    mod.rs          `pub mod` list + shared helpers (`badge_class`)
  screens/          routed screens: `view(route) -> Vec<E>`; mod.rs maps routes to screens
  support/          browser-persisted UI state: theme, open demo tabs, stored flags, popover
  ui/               icons (`icons::icon(Icon, size)`); `icon_data.rs` holds the Lucide bodies
assets/
  css/              the TS stylesheets, byte-identical copies, plus fonts.css
  fonts/            Latin woff2 subsets (Archivo, Fragment Mono)
  favicon.svg
index.html          the page; applies the saved theme before first paint, then loads app.js
tools/mincss.rs     std-only CSS concatenator/minifier, compiled with plain rustc by the build script
scripts/build-ui.sh (repo root) builds dist/
```

## Build

Prerequisites: Rust with the `wasm32-unknown-unknown` target, the `wasm-bindgen` CLI at the version pinned in
`Cargo.toml` (`=0.2.130`; the script checks it), `wasm-opt` (binaryen) and `gzip`.

```
scripts/build-ui.sh
```

Outputs in `dist/`: `index.html`, `app.js`, `app.wasm`, `app.css`, `favicon.svg`, the two fonts, each with a
`.gz` sibling, and `manifest.txt`. The manifest is what `crates/d2d-studio/build.rs` reads: one
`<path> <content-type>` line per file (`#` comments allowed). Every listed file needs its `.gz`.

`SKIP_WASM_OPT=1` skips `wasm-opt` for faster iteration. `CARGO_TARGET_DIR` is honoured.

## Dev loop

```
cargo test -p d2d-ui                                 # host tests for the pure modules
cargo check -p d2d-ui --target wasm32-unknown-unknown
scripts/build-ui.sh                                  # then rebuild d2d-studio (build.rs watches dist/)
```

Browser checks: serve `dist/` with `Content-Encoding: gzip` for the `.gz` files, and answer `/api/*` with the
DTO JSON (`d2d-api` defines the shapes). The Studio server does this for real; a throwaway mock is enough for UI
work. Hash routing means the static server needs no fallback.

Host tests (`cargo test -p d2d-ui`) cover the pure modules: `format`, `router`, `rt`, `api::client` (decoding),
`api::store`, and the layout helpers in `components::live_pages` and `components::project_sidebar`. Anything touching
`web_sys` is verified in the browser. `tools/mincss.rs` is compiled by the script with rustc, so its tests run
with `rustc --test` instead.

## State flow

1. **Server state** lives in `api::store` as a thread-local `Signal<State>`. Screens read it with
   `store::with_state(|s| ...)` inside an effect or `region`, so they re-render when it changes.
2. **Writes come from two places.** HTTP responses call `put_*`/`drop_*` (or `load_*`, which fetch and put). The
   Studio's event stream (`/api/events`, acquired by `store::acquire_live()` at startup, refcounted) calls the same
   setters for `job`, `demo`, `project`, `live` and `log` events. On reconnect the store resyncs.
3. **Route** is `router::route()`, a signal updated on `hashchange`. A screen is `screens::view(&route)`, rebuilt when
   the route changes; the old scope is disposed, so its listeners go with it.
4. **Local UI state** (open log rows, popover open, a cancel in flight) is a `Signal` inside the component's scope.
   Persisted UI state goes through `support::*` and `dom::storage_get/set`, using the same keys as the TS.
5. **Rules that bite**: never hold a `store::with_state` or `Signal::with` borrow while calling `set` on the same
   signal; a click handler that disposes its own region must use `dom::drop_later` for the closure.

## Conventions

- **Naming.** A TS file maps to a snake_case module at the same level: `components/ProjectSidebar.tsx` ->
  `components/project_sidebar.rs`. `lib/x.ts` -> `support/x.rs`. The `lib` folder is `support` because `lib` clashes
  with the crate root. The module doc starts `Port of \`packages/studio/src/...\`` so the source is one grep away.
- **Components** are `pub fn name(...) -> E` (or `-> Vec<E>` for a set of sibling nodes, as `top_bar` does).
  Props are plain arguments; reactive props are `Signal`s or closures. A component's TS `useState` becomes a `Signal`
  created inside the component; its `useEffect` becomes `rt::effect`.
- **Errors.** Use `d2d_types::{Error, Result, err!}`. Never `unwrap()`/`expect()` on a path that can fail at runtime.
  A DOM call that cannot fail for a literal reason may ignore its result, with a comment saying why.
- **CSS class names** are the TS class names, unchanged. The stylesheets are copies, so markup must match them.
- **Keep the doc comments honest**: say why, and name the TS source.

## Recipes

### Add a component

1. Create `src/components/<snake_name>.rs` with `pub fn <name>(...) -> E`.
2. Register it in `src/components/mod.rs`: add `pub mod <snake_name>;` in the alphabetical block.
3. Use it with `use crate::components::<snake_name>::<name>;`.

### Add a screen

1. Create `src/screens/<name>.rs` with `pub fn view(...) -> Vec<E>`. Start with `top_bar(Active::..., demo_id, crumb,
   actions)` so the header matches the other screens.
2. Register it in `src/screens/mod.rs`:
   - `pub mod <name>;` next to `pub mod demo; pub mod projects;`
   - a `Route` variant in `src/router.rs` (parse it in `parse_route`, add its `*_href` helper)
   - a match arm in `screens::view`: `Route::<Variant> { .. } => <name>::view(..)`
3. If the screen needs CSS that is not already in `assets/css/`, add the file there and add it to the `mincss`
   argument list in `scripts/build-ui.sh`, after the files already there (later rules win).
4. Port the data it reads (client functions and store setters) before the screen; see PORTING.md.

### Add an icon

1. Add a variant to `Icon` in `src/ui/icon_data.rs`, and its arm in `body`. Copy the children of the `<svg>` from
   `https://lucide.dev/icons/<kebab-name>` (24x24 grid, no wrapper).
2. Use it with `icons::icon(Icon::Name, size)`.

### Add an endpoint

1. Add `pub async fn <name>(...) -> Res<T>` to `src/api/client.rs`, mirroring `packages/studio/src/api/client.ts`.
   Reuse the DTO types from `d2d-api`.
2. Keep any new store write in `api/store.rs` (`put_*`/`drop_*`), so SSE and HTTP share one path.

## Dom builder cheat sheet

`E::new("tag")` then chain: `.class(s)`, `.attr(k, v)`, `.flag(k, on)`, `.current(on)` (aria-current),
`.text(s)`, `.text_with(f)`, `.child(e)`, `.children(es)`, `.on_click(f)`, `.on(event, f)`, `.on_submit(f)`,
`.bind_class(f)`, `.bind_attr_with(k, f)`, `.bind_flag(k, f)`, `.bind_value(signal)`, `.bind_checked(signal)`,
`.region(key, build)`, `.into_node()`. `E::svg(tag)` for SVG elements.

Reactivity: `Signal::new`, `.get()`, `.set()`, `.update()`, `.with(f)`; `effect`, `memo`, `batch`, `untrack`,
`on_cleanup`, `root`, `Scope`.
