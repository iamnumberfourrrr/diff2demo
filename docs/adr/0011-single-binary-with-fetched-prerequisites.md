# Release as one binary per platform; Kokoro, its model and Chromium are downloaded by first-time setup, and `doctor` checks them

`diff2demo` is released as one compiled executable per platform (`bun build --compile`), carrying the CLI, `core`, the planner, the Studio server and the Studio web UI. **Kokoro is not bundled.** Everything that cannot reasonably live inside the binary is downloaded once by `diff2demo setup` (also run on first need, and by the installer) into the user directory, and verified by `diff2demo doctor`:

- the **voice pack**: `kokoro-js`, `@huggingface/transformers`, the platform's `onnxruntime-node` binding and `sharp`, plus a small `synth.mjs` worker (about 56 MB compressed);
- the Kokoro model (~90 MB, from Hugging Face, already cached under `<userDir>/models`);
- Chromium (~150 MB, Playwright's installer, pinned to the bundled Playwright version).

`git` and the optional `claude` CLI stay external and are only checked. This keeps [ADR 0003](./0003-local-studio-no-hosted-service.md)'s "one install, no hosted service" and removes the clone, `npm install`, Playwright install and Studio build steps from every user's setup. A user whose voice provider is `say`, `openai` or `elevenlabs` never downloads Kokoro.

## Evidence

A first spike compiled the current CLI (Bun 1.4.4, macOS arm64, 0.5 s, 101 MB). It runs and starts the Studio, but:

- The Studio UI is not served: `dist/` is located through `import.meta.url`, which is not a real directory in the binary.
- `ffmpeg-static` resolves to the build machine's `node_modules` path, so the binary only works where it was built.
- `kokoro-js` fails with `ERR_DLOPEN_FAILED`: `onnxruntime-node` loads `libonnxruntime.1.21.0.dylib` next to its `.node` file, and neither is embedded.

A second spike tried loading a downloaded Kokoro from disk:

- `import()` of a downloaded `kokoro.js` from the compiled binary fails: the binary resolves no bare package names from files on disk (`Cannot find package '@huggingface/transformers'`), with or without `NODE_PATH`; the same holds for a pre-bundled copy that leaves `onnxruntime-node` external.
- `BUN_BE_BUN=1 ./binary synth.mjs …` works: the compiled executable then behaves as plain Bun, resolves packages from the pack's `node_modules`, and wrote a wav from the cached model in 1.4 s.
- The pack can be pruned: dropped `onnxruntime-web`, the other five platforms' onnx bindings and every `@img` package except the platform's. `sharp` and `@img/colour` cannot go: the transformers import fails without them. Result: 140 MB unpacked, 55.7 MB as `.tar.gz`, against 409 MB for a plain `npm install`.
- Playwright's CLI runs the same way and resolved the pinned Chromium build (158, `chromium-1254`) and its download URL.

## Considered Options

- **`bun build --compile` (chosen):** the codebase is TypeScript run directly, Bun is already the dev runtime here, the output starts in under a second, and `--target` exists for cross-builds. Native pieces are handled outside the binary (below).
- **Node SEA (`node --experimental-sea-config`):** official, but it embeds one CommonJS script and no native addons, so the ESM workspace, `playwright`, `sharp` and `onnxruntime-node` would all need a hand-written bundler step and sidecar files. More work for the same result.
- **`pkg`-style or Deno compile:** unmaintained or a different module and `node:` compatibility surface from the one the Studio and Playwright are tested on.
- **Keep `npm install -g` from a private registry:** smallest change, but it keeps Node ≥ 22.18, the Playwright step and the native downloads on the user's side, which is the problem.
- **Bundle Kokoro and its runtime in the binary (rejected):** the binary does not load it (spike), and extracting 200 MB of native files per platform at run time would make every download carry a voice most users of `openai` or `say` never use.
- **Voice pack from the npm registry at setup (rejected for now):** no hosting and no auth, but the binary would have to resolve a dependency tree without npm; the pack is built once in CI from the lockfile instead.
- **Bundle Chromium too:** a ~400 MB binary per platform and a Chromium security-update pipeline we do not want; Playwright pins a build we can fetch.

## How the voice runs

The `kokoro` provider starts one long-lived helper, `process.execPath` with `BUN_BE_BUN=1` running the pack's `synth.mjs`, and sends it one line of text per Narration; the model loads once per run, not once per Step. From source (development) the same worker runs under `node`, so there is one code path. The pack is pinned to the binary's version and unpacked to `<userDir>/runtime/voice-<version>/`.

## Consequences

- `diff2demo setup` is a product feature with a first-run prompt, an offline failure that names what to copy in, and an idempotent re-run. `doctor` is the same prerequisite list as a report, and `doctor --fix` runs `setup`.
- Hosting: the pack is a release asset of the private repository, so `setup` needs `gh` or `GITHUB_TOKEN` until the repository is public. Chromium and the model come from public hosts.
- Release builds run per platform on a native runner, because ffmpeg, onnxruntime, sharp and Chromium are per-platform. The build is not reproducible across machines until pinned asset hashes are committed.
- The Studio UI and ffmpeg resolve through one run-time asset function each, with a disk implementation (development) and an embedded or fetched one (binary). `ffmpeg-static` is no longer imported at module load.
- Kokoro now has a failure mode of its own (child process, pack version mismatch); `doctor` checks it by synthesizing one word.
- The binary is ad-hoc signed on macOS; real signing and notarization are deferred to the public release.
