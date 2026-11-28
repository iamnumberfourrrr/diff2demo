#!/usr/bin/env bash
# Builds the Studio web UI into crates/d2d-ui/dist/ (what crates/d2d-studio/build.rs embeds).
#
# Needs: a Rust toolchain with the wasm32-unknown-unknown target, the `wasm-bindgen` CLI at exactly the version
# pinned in crates/d2d-ui/Cargo.toml, `wasm-opt` (binaryen) and `gzip`. No Node, no npm.
# Env: CARGO_TARGET_DIR (default: <repo>/target), WASM_OPT (default: wasm-opt on PATH), SKIP_WASM_OPT=1 to skip it.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
crate="$root/crates/d2d-ui"
dist="$crate/dist"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

command -v wasm-bindgen >/dev/null || { echo "build-ui: wasm-bindgen CLI not found (cargo install wasm-bindgen-cli --version =<pin>)" >&2; exit 1; }
pin="$(sed -n 's/^wasm-bindgen = "=\(.*\)"/\1/p' "$crate/Cargo.toml")"
have="$(wasm-bindgen --version | awk '{print $2}')"
[ "$pin" = "$have" ] || { echo "build-ui: wasm-bindgen CLI is $have but Cargo.toml pins $pin" >&2; exit 1; }
wasm_opt="${WASM_OPT:-wasm-opt}"
if [ -z "${SKIP_WASM_OPT:-}" ]; then
  command -v "$wasm_opt" >/dev/null || { echo "build-ui: wasm-opt not found (brew install binaryen, or SKIP_WASM_OPT=1)" >&2; exit 1; }
fi

# 1. Size-tuned release build. The root Cargo.toml's [profile.release] already says this; the env vars make the
#    script independent of it (and of any future change there).
export CARGO_PROFILE_RELEASE_OPT_LEVEL=z
export CARGO_PROFILE_RELEASE_LTO=fat
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_PANIC=abort
# Not `strip = true`: wasm-bindgen reads the target_features section, and strips names/producers itself below.
export CARGO_PROFILE_RELEASE_STRIP=none
export CARGO_PROFILE_RELEASE_DEBUG=false
export CARGO_PROFILE_RELEASE_INCREMENTAL=false
(cd "$root" && cargo build -p d2d-ui --release --target wasm32-unknown-unknown)
raw_wasm="$target_dir/wasm32-unknown-unknown/release/d2d_ui.wasm"

# 2. JS glue + wasm. `--target web`: an ES module that loads the wasm by URL; no bundler, no typescript.
wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section \
  --out-dir "$work" --out-name app "$raw_wasm"
if [ -z "${SKIP_WASM_OPT:-}" ]; then
  "$wasm_opt" -Oz --converge --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals \
    --enable-reference-types --enable-multivalue --strip-debug --strip-producers \
    "$work/app_bg.wasm" -o "$work/app.wasm"
else
  mv "$work/app_bg.wasm" "$work/app.wasm"
fi
echo "wasm: cargo $(wc -c < "$raw_wasm"), wasm-bindgen $(wc -c < "$work/app_bg.wasm" 2>/dev/null || echo skipped), wasm-opt $(wc -c < "$work/app.wasm") bytes"

# 3. CSS: concatenate in the TS import order and minify with the std-only tool.
rustc --edition 2024 -C opt-level=1 "$crate/tools/mincss.rs" -o "$work/mincss"
css="$crate/assets/css"
"$work/mincss" "$css/fonts.css" "$css/base.css" "$css/projects.css" "$css/workspace.css" "$css/demo.css" \
  "$css/live.css" "$css/motion.css" > "$work/app.css"

# 4. Assemble dist/ with exactly the files the Studio serves, then gzip each (the server sends the .gz as-is).
rm -rf "$dist"
mkdir -p "$dist"
cp "$crate/index.html" "$dist/index.html"
cp "$work/app.js" "$work/app.wasm" "$work/app.css" "$dist/"
cp "$crate/assets/favicon.svg" "$dist/favicon.svg"
cp "$crate/assets/fonts/"*.woff2 "$dist/"

manifest="$dist/manifest.txt"
{
  echo "# <path> <content-type>; each path has a <path>.gz sibling. Written by scripts/build-ui.sh; read by crates/d2d-studio/build.rs."
  for f in index.html app.js app.wasm app.css favicon.svg archivo-latin-wdth-normal.woff2 fragment-mono-latin-400-normal.woff2; do
    case "$f" in
      *.html) type="text/html; charset=utf-8" ;;
      *.js) type="text/javascript; charset=utf-8" ;;
      *.wasm) type="application/wasm" ;;
      *.css) type="text/css; charset=utf-8" ;;
      *.svg) type="image/svg+xml" ;;
      *.woff2) type="font/woff2" ;;
    esac
    echo "$f $type"
  done
} > "$manifest"

printf '%-40s %9s %9s\n' file raw gzip-9
while read -r f _; do
  case "$f" in '#'*|'') continue ;; esac
  gzip -9 -n -c "$dist/$f" > "$dist/$f.gz"
  printf '%-40s %9d %9d\n' "$f" "$(wc -c < "$dist/$f")" "$(wc -c < "$dist/$f.gz")"
done < "$manifest"
printf '%-40s %9d %9d\n' total \
  "$(cat $(grep -v '^#' "$manifest" | awk -v d="$dist/" '{print d $1}') | wc -c)" \
  "$(cat "$dist"/*.gz | wc -c)"
