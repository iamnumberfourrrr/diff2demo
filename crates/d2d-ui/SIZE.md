# d2d-ui size

Measured with `scripts/build-ui.sh` (bytes). "gz" is `gzip -9 -n`, which is what `d2d-studio` embeds.

| File | raw | gz |
|---|---:|---:|
| index.html | 908 | 526 |
| app.js (wasm-bindgen glue) | 26,394 | 5,147 |
| app.wasm | 624,796 | 221,625 |
| app.css | 51,112 | 10,244 |
| favicon.svg | 284 | 213 |
| archivo-latin-wdth-normal.woff2 | 90,104 | 90,152 |
| fragment-mono-latin-400-normal.woff2 | 25,224 | 25,252 |
| **total** | **818,822** | **353,159** |

The woff2 files are already compressed, so their `.gz` siblings are slightly larger than the originals. `d2d-studio` embeds the `.gz` files only.

## The wasm pipeline

| Stage | app.wasm bytes |
|---|---:|
| `cargo build --release` output (`wasm32`, LTO fat, `opt-level=z`, 1 codegen unit, `panic=abort`) | 4,088,468 |
| after `wasm-bindgen --remove-name-section --remove-producers-section` | 700,965 |
| after `wasm-opt -Oz --converge` with feature flags, `--strip-debug --strip-producers` (shipped) | 624,796 |

`wasm-opt` variants measured on an earlier build of the same code (before the brand fix, which moved the count by about 140 bytes):

| Variant | bytes |
|---|---:|
| `-Oz` | 625,362 |
| `-Oz --converge` (shipped, now 624,796) | 624,657 |
| `-Os` | 634,869 |
| `-O3` | 640,107 |
| `-Oz --converge --low-memory-unused --zero-filled-memory` | 619,099 (not used) |

Not used: about 5 KB smaller, but its assumptions about memory layout were not checked against the Rust data segments.

## Decisions

- **`strip = none` in the script.** `strip = true` removed the `target_features` custom section that `wasm-bindgen` needs. Stripping is done by the explicit `--remove-*` flags and `wasm-opt --strip-*` instead.
- **Feature flags.** `wasm-opt` runs with `bulk-memory`, `nontrapping-float-to-int`, `sign-ext`, `mutable-globals`, `reference-types` and `multivalue`, which the Rust output needs. No memory-only flags.
- **Manifest.** `build.rs` reads the content type as everything after the first whitespace. `manifest.txt` therefore lists `<path> <content-type>` only. Sizes are in this file and in the script's output, not in the manifest.

## Where the bytes go

Per-crate breakdown of the release wasm before `wasm-opt`, names kept (approximate):

| Crate | size |
|---|---:|
| d2d_ui | ~3.7 MB |
| serde | ~2.3 MB |
| alloc | ~1.1 MB |
| serde_json | ~0.95 MB |
| core | ~0.94 MB |
| d2d_api | ~0.77 MB |
| d2d_types | ~0.21 MB |

Most of the serde cost is JSON-deserialize monomorphisations: `api::store::resync`, `connect`, `client::live_list`, `load_projects`. Each new response type that a screen decodes adds more. If the budget tightens, the next step is to decode through a small hand-written reader for the hot DTOs (not done).

## Reproducing

```
source ~/.cargo/env
export CARGO_TARGET_DIR=/tmp/d2d-target-uifoundation
scripts/build-ui.sh          # prints the table above for the current tree
SKIP_WASM_OPT=1 scripts/build-ui.sh   # faster, larger app.wasm (for iteration only)
```
