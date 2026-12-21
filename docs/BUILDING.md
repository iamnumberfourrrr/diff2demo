# Building, testing and releasing diff2demo

diff2demo is a Cargo workspace that produces one binary, `diff2demo` (CLI, planner, browser engine, Studio server), with the Studio's web UI (Rust compiled to WebAssembly) embedded in it. Why it is built this way: [ADR 0012](adr/0012-rewrite-in-rust-for-the-smallest-binary.md).

**Status of this document:** the commands below were written from the build scripts and from what each crate's author ran. Items that nobody has run are listed under [Not yet verified](#not-yet-verified).

## 1. What you need

To build:

| Tool | Why | Install |
|---|---|---|
| Rust stable with edition 2024 support (developed on 1.100) | everything | `rustup` |
| the `wasm32-unknown-unknown` target | the Studio UI | `rustup target add wasm32-unknown-unknown` |
| `wasm-bindgen` CLI, **exactly** the version pinned in `crates/d2d-ui/Cargo.toml` (`0.2.130`) | JS glue for the UI; `scripts/build-ui.sh` refuses a different version | `cargo install wasm-bindgen-cli --version 0.2.130 --locked` |
| `wasm-opt` (binaryen) | shrinks the UI's wasm (`SKIP_WASM_OPT=1` skips it) | `brew install binaryen` / `apt install binaryen` |
| `gzip`, `git`, `curl` | the UI is embedded gzipped; tests and runtime use git and curl | system |

No Node or npm is needed anywhere. The old TypeScript implementation was deleted at the v1.0 cut; it is preserved at the git tag `ts-final` (`git show ts-final:packages/core/src/change.ts`), which is where the "Port of `packages/…`" comments in the crates point.

To run what you built (the Demo path), see `diff2demo doctor`: ffmpeg, a Chrome, `espeak-ng` plus the Kokoro runtime for the default voice, a planner key or the `claude` CLI. `diff2demo setup` downloads ffmpeg, Chrome for Testing and the Kokoro pieces into the user directory.

## 2. Build

```bash
scripts/build-ui.sh                      # 1. the UI -> crates/d2d-ui/dist/ (gitignored)
cargo build --release -p diff2demo       # 2. the binary -> target/release/diff2demo
```

Order matters. `crates/d2d-studio/build.rs` reads `crates/d2d-ui/dist/manifest.txt` and embeds the `*.gz` files with `include_bytes!` (the server sends them with `Content-Encoding: gzip`, so the binary carries no decompressor). Without `dist/` the build still succeeds, and the Studio serves a "Studio UI not built" page.

`scripts/release.sh [--skip-ui]` does both steps, then prints the binary's size in bytes and its SHA-256. `CARGO_TARGET_DIR` moves the target directory for both scripts.

What `build-ui.sh` produces in `dist/`: `index.html`, `app.js` (wasm-bindgen glue), `app.wasm`, `app.css`, `favicon.svg`, the two Latin-subset woff2 fonts, each with a `.gz` sibling, and `manifest.txt`. Sizes from the last run (bytes):

| | raw | gzip -9 |
|---|---:|---:|
| `app.wasm` | 1,212,938 | 447,793 |
| whole `dist/` | 1,425,504 | 581,725 |

The CLI alone (no Studio, no UI) measured 989,648 bytes as a release build. The size of the release binary with everything linked, UI included, has not been measured yet: run `scripts/release.sh` and read its last lines. Release profile (root `Cargo.toml`): `opt-level = "z"`, fat LTO, one codegen unit, `panic = "abort"`, `strip = true`.

Day-to-day development builds are plain `cargo build -p diff2demo` (debug) and `cargo build -p demo-app` (the example Target App, needed by some tests). Use a private target directory when several builds run at once (`CARGO_TARGET_DIR=/tmp/d2d-target-mine`): cargo serialises builds on one directory.

UI development loop: edit `crates/d2d-ui`, run `cargo test -p d2d-ui` (pure logic runs on the host), `cargo check -p d2d-ui --target wasm32-unknown-unknown`, then `scripts/build-ui.sh` and rebuild `diff2demo`. `crates/d2d-ui/README.md` describes serving `dist/` against a mock API; `crates/d2d-ui/PORTING.md` maps each React file of the old UI to its Rust module; `crates/d2d-ui/SIZE.md` records size measurements.

## 3. Test

```bash
# everything except the wasm UI and the example app
cargo test --workspace --exclude d2d-ui --exclude demo-app
# the UI: host-side logic, then a wasm compile check
cargo test -p d2d-ui
cargo check -p d2d-ui --target wasm32-unknown-unknown
# one crate
cargo test -p d2d-types   # also d2d-http, d2d-ai, d2d-media, d2d-kokoro, d2d-cdp, d2d-run, d2d-live, d2d-studio, d2d-api, d2d-setup, diff2demo
```

Environment the tests read:

| Variable | Used for |
|---|---|
| `DIFF2DEMO_FFMPEG` | the ffmpeg binary (otherwise `<user dir>/bin/ffmpeg` from `diff2demo setup --only ffmpeg`, then `ffmpeg` on PATH) |
| `DIFF2DEMO_CHROME` | the Chrome for browser tests (otherwise: Chrome for Testing from `setup`, a Playwright cache build, `/Applications/Google Chrome.app`, then `chrome`/`chromium` on PATH) |
| `DIFF2DEMO_HOME` | the user directory (default `~/.config/diff2demo`); point it at a temp folder to keep tests off your real Demos, Auth Profiles and models |
| `ORT_DYLIB_PATH` | a specific ONNX Runtime library for Kokoro |

How the suites are organised:

- **Pure crates** (`d2d-types`, `d2d-http`, `d2d-api`, `d2d-ai`, `d2d-setup`, `diff2demo`'s `args` and `doctor`): no browser or ffmpeg. `d2d-ai` builds temporary git repositories and fake planner servers/`claude` scripts; `d2d-http` talks to its own server on port 0.
- **Media** (`d2d-media`): integration tests use real ffmpeg (resolved as the product does, see above) with generated clips, and skip with a note when there is none.
- **Browser crates** (`d2d-cdp`, `d2d-live`, `d2d-run`): launch a real headless Chrome against small pages served by the tests; `d2d-live` and `d2d-run` also start `examples/demo-app` (`cargo build -p demo-app` first). Each test binary serialises its Chrome-launching tests behind a lock, because many concurrent Chromes made connections drop on a 16 GB machine. Cargo runs test binaries one after another, so `cargo test -p <crate>` is stable; running several browser crates' tests at the same moment is not. The tests print a note and skip when Chrome, ffmpeg or the demo-app binary is missing.
- **Studio server** (`d2d-studio`): integration tests run the real HTTP server against a scripted `FakeEngine` (the dev-dependency turns on the `testing` feature by itself).
- **Kokoro** (`d2d-kokoro`): unit tests always run; the synthesis test needs the ONNX Runtime library, the model, `espeak-ng` and a `DIFF2DEMO_HOME` that holds them, and skips with a printed reason otherwise.

### Manual smoke test of a build

```bash
diff2demo --version
diff2demo doctor                  # exit 0 = nothing to fix; --json for a machine-readable report
diff2demo setup                   # asks, then downloads what doctor reported missing
cargo build -p demo-app           # the example Target App (examples/demo-app)
diff2demo render --plan <a plan file> --out /tmp/demo/demo.mp4
diff2demo studio                  # http://127.0.0.1:4545/
```

The render writes `demo.mp4`, `.srt`, `.preview.gif`, `.guide.md` + `.guide/`, `.report.md`, and the Takes in `demo.takes/`. A second identical run films nothing and only joins the Takes; `--retake 2,5` films those Steps again. To try the planner without a Change, `diff2demo plan --brief "…"` plans from the start page of the running Target App.

## 4. Release

1. Set the version once in the root `Cargo.toml` (`[workspace.package] version`). `diff2demo --version` prints it.
2. Commit, then tag and push: `git tag v0.4.0 && git push origin v0.4.0`.
3. `.github/workflows/rust.yml` does the rest on a `v*` tag (it was removed on 2026-11-28 while the repository was private and over its Actions limit, and restored on 2026-12-21 once the repository was public, where Actions is free):
   - `ui` job: builds `crates/d2d-ui/dist` once (the wasm is platform independent) and uploads it as an artifact.
   - `test` job: `cargo test --workspace --exclude d2d-ui --exclude demo-app` on linux x64, linux arm64, macOS arm64 and macOS x64, with the UI artifact, ffmpeg and the demo-app in place.
   - `smoke` job: on each of the four platforms, `cargo build --release -p diff2demo -p demo-app`, then `scripts/smoke.sh` in a fresh user directory (`setup --yes`, `doctor`, the embedded Studio UI, a full Kokoro render of `examples/demo-app/smoke.plan.json`, `stats`). It writes `metrics-<platform>.json` (binary size, render wall time per Demo minute); on a tag, `scripts/compare-metrics.sh` prints the change against the previous release. It also runs weekly, because Chrome and the pinned downloads drift without a commit of ours.
   - `release` job (tags only, after `test` and `smoke` pass): publishes the GitHub Release with `diff2demo-<platform>` (`linux-x64`, `linux-arm64`, `darwin-arm64`, `darwin-x64`), its `.sha256` and the metrics file. These are the names `install.sh` downloads.
4. To release by hand (no Actions): on each platform run the test command above, `scripts/release.sh`, `cargo build --release -p demo-app` and `scripts/smoke.sh target/release/diff2demo target/release/demo-app metrics-<platform>.json` in a fresh user directory (leave `SMOKE_HOME` unset; on Ubuntu 23.10+, Chrome for Testing needs `sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0`, or it aborts with "No usable sandbox!"), then attach `target/release/diff2demo` renamed `diff2demo-<platform>`, its `.sha256` (`shasum -a 256`) and the metrics file to the GitHub Release of the tag.

Installing a release: `install.sh` (repository root) downloads `diff2demo-<platform>` and its checksum, verifies it, installs to `~/.local/bin` and runs `setup` and `doctor`. While the repository is private, set `GITHUB_TOKEN` or sign in with `gh`; once it is public no token is needed.

macOS notes: the linker ad-hoc signs Apple-silicon binaries, which is enough to run them. There is no Developer ID signing or notarization (deferred to the public release); a binary downloaded with a browser carries the quarantine flag (`xattr -d com.apple.quarantine diff2demo`), one downloaded with `gh` or `curl` does not.

What a release does **not** contain, by design: ffmpeg, a Chrome, the ONNX Runtime and Kokoro model, `espeak-ng`. `diff2demo setup` fetches the first four into the user directory (`bin/ffmpeg`, `browsers/`, `runtime/onnxruntime/`, `models/`); `espeak-ng`, `git` and `curl` come from the system package manager.

## Verification status

As of 2026-11-20, on **macOS arm64 only**.

**Run and passing:**

- `cargo test --workspace --exclude d2d-ui --exclude demo-app`, `cargo test -p d2d-ui`, `cargo check -p d2d-ui --target wasm32-unknown-unknown`.
- `scripts/release.sh`: the release binary with the UI embedded is 2,001,360 bytes.
- `scripts/smoke.sh` on that binary, with a copy of a populated user directory: `doctor`, the embedded UI served, a full Kokoro render of `examples/demo-app/smoke.plan.json` (8 Steps, 68.6 s Demo in 122.8 s on an idle machine, 145 s under load), `stats`.
- The Studio, driven in a real browser against the Rust server: Blank Demo, Live Page, hand sign-in, Auth Profile, Start Point, Teach, the off-the-Plan banner, Draft Narration, Plan from a Brief, Film every Step and one Step, Render, Outputs, Pick, Replay, and accepting a Repair.
- A hosted planner (OpenRouter) and the `claude` CLI planner, live.
- `install.sh` against a local server: install, checksum mismatch (nothing installed), missing asset.

**From the GitHub Actions runs on 2026-11-27, before the workflow was removed for a while:** the test job passed on linux x64, linux arm64, macOS arm64 (`macos-15`) and macOS x64 (`macos-15-intel`). Two timing-sensitive tests failed once each and passed on other runs: `d2d-http` `a_stream_notices_the_client_leaving` and `d2d-studio` `live_stream_sends_the_latest_frame_to_a_new_viewer`. `scripts/smoke.sh` with `setup --yes` from an empty user directory (Chrome for Testing, ffmpeg and the Kokoro pieces all downloaded fresh, then a full render) passed on all four platforms; linux arm64 needed the AppArmor setting above. The ONNX Runtime now comes from the PyPI wheels; the GitHub release archives return 404.

**Not verified:**

- `install.sh` against a real release (no release has been published).
- The workflow's `release` job: no `v*` tag has been pushed since the workflow was written.
- Studio: planning from commits, the Storyboard tab, rejecting a Repair, the login window, the git controls, cancelling a job.
- The Anthropic and OpenAI-compatible planners against a live API (wire format only).
- Combobox rendering in the page snapshot (`d2d-cdp`) against a reference.
