#!/usr/bin/env bash
# Prints how a release's metrics.json differs from the previous release's. A change above 10 % is flagged as a
# GitHub warning: size and speed are tracked budgets, not a gate (docs/CHARTER.md, decision 4), so this never fails.
#
#   scripts/compare-metrics.sh <previous metrics.json> <new metrics.json>
set -euo pipefail
old=$1
new=$2

row() {
  local label=$1 key=$2 a b
  a=$(jq -r ".$key" "$old")
  b=$(jq -r ".$key" "$new")
  if [ "$a" = null ] || [ "$b" = null ]; then
    printf '%-34s %12s %12s\n' "$label" "$a" "$b"
    return
  fi
  local pct
  pct=$(awk -v a="$a" -v b="$b" 'BEGIN { printf "%+.1f", (a == 0 ? 0 : (b - a) * 100 / a) }')
  printf '%-34s %12s %12s %8s %%\n' "$label" "$a" "$b" "$pct"
  if awk -v p="$pct" 'BEGIN { exit !(p > 10) }'; then
    echo "::warning title=${label} grew ${pct} %::${label} went from ${a} to ${b}. A regression above 10 % needs a written justification in the PR."
  fi
}

printf '%-34s %12s %12s %10s\n' "" "previous" "new" "change"
row "binary size (bytes)" binaryBytes
row "render wall s per Demo minute" renderWallSecondsPerDemoMinute
