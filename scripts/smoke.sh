#!/usr/bin/env bash
# The release gate (docs/ROADMAP.md, Release). Runs a built diff2demo binary through the path a user takes and
# writes metrics.json: binary size and render wall time per Demo minute.
#
#   scripts/smoke.sh <diff2demo binary> <demo-app binary> [metrics.json]
#
# Needs: curl, jq, git, espeak-ng (the default voice), and network for `setup` unless SMOKE_HOME is set.
# SMOKE_HOME=<dir>  reuse that user directory (models, Chrome, ffmpeg already there) instead of a fresh one that
#                   `setup --yes` fills. A release run uses the fresh one; a developer re-running locally can skip the downloads.
set -euo pipefail

bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
app=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
root=$(cd "$(dirname "$0")/.." && pwd)
metrics=${3:-$PWD/metrics.json}
work=$(mktemp -d)
studio=""
cleanup() {
  [ -n "$studio" ] && kill "$studio" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

export DIFF2DEMO_HOME=${SMOKE_HOME:-$work/home}
step() { printf '\n• %s\n' "$*"; }
fail() { printf '✗ %s\n' "$*" >&2; exit 1; }

step "version"
"$bin" --version

if [ -z "${SMOKE_HOME:-}" ]; then
  step "setup (fresh user directory)"
  "$bin" setup --yes
fi

step "doctor"
"$bin" doctor --json > "$work/doctor.json" || { cat "$work/doctor.json"; fail "doctor reports a failing check"; }
jq -e '.ok' "$work/doctor.json" > /dev/null || fail "doctor: not ok"

step "studio serves the embedded UI"
"$bin" studio --no-open --port 4690 > "$work/studio.log" 2>&1 &
studio=$!
for _ in $(seq 1 50); do
  curl -fsS --compressed http://127.0.0.1:4690/ -o "$work/index.html" 2> /dev/null && break
  sleep 0.2
done
[ -s "$work/index.html" ] || { cat "$work/studio.log"; fail "the Studio did not answer"; }
grep -q 'Studio UI not built' "$work/index.html" && fail "the binary has no embedded Studio UI (run scripts/build-ui.sh first)"
grep -q 'app.js' "$work/index.html" || fail "the Studio did not serve its index page"
curl -fsS --compressed -o /dev/null http://127.0.0.1:4690/app.wasm || fail "the Studio did not serve app.wasm"
kill "$studio" && wait "$studio" 2> /dev/null || true
studio=""

step "render a Plan against the example Target App"
mkdir -p "$work/out"
cp "$root/examples/demo-app/smoke.plan.json" "$work/out/smoke.plan.json"
"$bin" render --repo "$root/examples/demo-app" --url http://127.0.0.1:4691 --start "PORT=4691 $app" \
  --voice kokoro --plan "$work/out/smoke.plan.json" --out "$work/out/demo.mp4"
for f in demo.mp4 demo.srt demo.preview.gif demo.guide.md demo.report.md; do
  [ -s "$work/out/$f" ] || fail "the render did not write $f"
done

step "stats reads the ledger"
"$bin" stats --json > "$work/stats.json"
jq -e '.entries >= 1 and .rendered >= 1' "$work/stats.json" > /dev/null || fail "the render is not in the run ledger"
pace=$(jq -r '.medianWallSPerDemoMin // empty' "$work/stats.json")
[ -n "$pace" ] || fail "the ledger has no render pace (no Demo length recorded)"

step "metrics"
jq -n \
  --arg version "$("$bin" --version | awk '{print $2}')" \
  --arg platform "$(uname -sm)" \
  --argjson bytes "$(wc -c < "$bin" | tr -d ' ')" \
  --argjson pace "$pace" \
  '{version: $version, platform: $platform, binaryBytes: $bytes, renderWallSecondsPerDemoMinute: $pace}' | tee "$metrics"
printf '\n✓ smoke test passed\n'
