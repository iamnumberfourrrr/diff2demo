#!/bin/sh
# Installs diff2demo: downloads the release binary for this machine, verifies its checksum, puts it on PATH, then
# runs `diff2demo setup` and `diff2demo doctor`. Needs curl and shasum (or sha256sum). No token is needed once the
# repository is public; while it is private, set GITHUB_TOKEN or have `gh` signed in.
#
#   curl -fsSL https://raw.githubusercontent.com/iamnumberfourrrr/diff2demo/main/install.sh | sh
#
# DIFF2DEMO_VERSION=v0.4.0   install this tag instead of the latest release
# DIFF2DEMO_BIN_DIR=DIR      install into DIR (default ~/.local/bin)
# DIFF2DEMO_BASE_URL=URL     download from URL/<asset> (a mirror, or a local server for testing)
# DIFF2DEMO_SKIP_SETUP=1     only install the binary
set -eu

repo=${DIFF2DEMO_REPO:-iamnumberfourrrr/diff2demo}
bin_dir=${DIFF2DEMO_BIN_DIR:-$HOME/.local/bin}

say() { printf '%s\n' "$*"; }
die() { printf '✗ %s\n' "$*" >&2; exit 1; }

case "$(uname -s)" in
  Darwin) os=darwin ;;
  Linux) os=linux ;;
  *) die "diff2demo runs on macOS and Linux (Windows through WSL); this is $(uname -s)" ;;
esac
case "$(uname -m)" in
  arm64 | aarch64) arch=arm64 ;;
  x86_64 | amd64) arch=x64 ;;
  *) die "no build for $(uname -m)" ;;
esac
asset=diff2demo-$os-$arch

if [ -n "${DIFF2DEMO_BASE_URL:-}" ]; then
  base=$DIFF2DEMO_BASE_URL
elif [ -n "${DIFF2DEMO_VERSION:-}" ]; then
  base=https://github.com/$repo/releases/download/$DIFF2DEMO_VERSION
else
  base=https://github.com/$repo/releases/latest/download
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fetch_public() { curl -fsSL "$base/$1" -o "$tmp/$1" 2> /dev/null; }

fetch_private() {
  # A private repository's assets are served through the API with a token.
  if [ -n "${GITHUB_TOKEN:-}" ]; then
    api=https://api.github.com/repos/$repo/releases/${DIFF2DEMO_VERSION:+tags/}${DIFF2DEMO_VERSION:-latest}
    url=$(curl -fsSL -H "Authorization: Bearer $GITHUB_TOKEN" "$api" |
      awk -v n="\"name\": \"$1\"" 'index($0, "\"url\":") { u = $0 } index($0, n) { print u; exit }' |
      sed 's/.*"url": "\([^"]*\)".*/\1/')
    [ -n "$url" ] && curl -fsSL -H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/octet-stream" "$url" -o "$tmp/$1" && return 0
  fi
  if command -v gh > /dev/null 2>&1; then
    gh release download ${DIFF2DEMO_VERSION:+"$DIFF2DEMO_VERSION"} --repo "$repo" -p "$1" -D "$tmp" --clobber && return 0
  fi
  return 1
}

say "• Downloading $asset"
for f in "$asset" "$asset.sha256"; do
  fetch_public "$f" || fetch_private "$f" ||
    die "could not download $f from $repo (a private repository needs GITHUB_TOKEN or a signed-in gh)"
done

say "• Verifying the checksum"
want=$(awk '{print $1}' "$tmp/$asset.sha256")
if command -v sha256sum > /dev/null 2>&1; then got=$(sha256sum "$tmp/$asset" | awk '{print $1}'); else got=$(shasum -a 256 "$tmp/$asset" | awk '{print $1}'); fi
[ "$want" = "$got" ] || die "checksum mismatch for $asset (expected $want, got $got)"

mkdir -p "$bin_dir"
install -m 755 "$tmp/$asset" "$bin_dir/diff2demo"
say "✓ Installed $bin_dir/diff2demo ($("$bin_dir/diff2demo" --version))"
case ":$PATH:" in *":$bin_dir:"*) ;; *) say "  Add $bin_dir to your PATH." ;; esac

if [ -z "${DIFF2DEMO_SKIP_SETUP:-}" ]; then
  say "• Setting up (downloads the voice, Chrome and ffmpeg once; asks first)"
  "$bin_dir/diff2demo" setup
  "$bin_dir/diff2demo" doctor || say "  doctor lists what is left to fix."
fi
