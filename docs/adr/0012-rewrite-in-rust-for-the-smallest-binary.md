# Rewrite everything in Rust; the binary carries only what must be ours

diff2demo is rewritten in Rust (branch `rust-rewrite`): the CLI, the engine, the planner, the Studio server and the Studio web UI (compiled to WebAssembly). The goal is the smallest possible release binary. This supersedes the `bun build --compile` route of [ADR 0011](./0011-single-binary-with-fetched-prerequisites.md), which produced 101 MB because it embeds a JavaScript runtime.

## Decisions

- **No async runtime, no TLS stack, no argument parser crate.** The program is synchronous: a thread per job, per browser connection and per HTTP connection, with a shared cancel flag. HTTPS (planner and voice APIs, downloads) goes through the system `curl`, configured over stdin so keys never appear in `ps`. This costs a prerequisite that every macOS and Linux machine already has, and saves the ~1 MB of a TLS stack.
- **No Playwright: raw Chrome DevTools Protocol.** A small websocket client (`tungstenite`, no TLS) drives Chrome. The selector engine, actionability waits, input emulation and the screencast are reimplemented against CDP (`d2d-cdp`). The `remote` browser source therefore speaks CDP only; Playwright's own `ws://` server protocol is not supported.
- **Prerequisites are external, found at run time, and fetched by `diff2demo setup`:** ffmpeg, a Chromium, the ONNX Runtime shared library and the Kokoro model (Kokoro is not bundled: [ADR 0011](./0011-single-binary-with-fetched-prerequisites.md) still holds for that), and `espeak-ng` for phonemes. `diff2demo doctor` checks them and explains each fix.
- **The Studio UI is Rust compiled to wasm** (`d2d-ui`), built with `wasm-bindgen` and `wasm-opt`, and embedded in the binary **already gzipped**: the server sends the bytes with `Content-Encoding: gzip`, so the binary has no decompressor. Only the Latin subset of the two fonts ships.
- **One workspace, one binary.** Library crates (`d2d-types`, `d2d-http`, `d2d-cdp`, `d2d-ai`, `d2d-media`, `d2d-kokoro`, `d2d-run`, `d2d-live`, `d2d-studio`, `d2d-api`, `d2d-ui`) are linked into `diff2demo` with fat LTO, `opt-level = "z"`, `panic = "abort"` and `strip`. Dependencies are added only with a measured size cost and `default-features = false`.

## Consequences

- Behaviour parity with the TypeScript product is the acceptance bar: the Plan v2 JSON, the config file, Auth Profile files (Playwright `storageState` shape), Takes directories and every Studio route keep their formats, so existing Demos and projects open unchanged.
- Selector semantics are ours to maintain. They cover what the planner is told it may write (CSS, `text=`, `role=`, `>>>`) and nothing more.
- Without Playwright's bundled browser management, `setup` downloads a Chrome for Testing build itself, and `doctor` reports which Chromium it found.
- The TypeScript packages are deleted from the branch once the Rust build passes the same end-to-end checks.
