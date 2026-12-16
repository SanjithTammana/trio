#!/bin/sh
# Install Trio on macOS or Linux (x64 or ARM64):
#   curl -fsSL https://raw.githubusercontent.com/SanjithTammana/trio/main/scripts/install.sh | sh
# Downloads the release archive for this machine, checks it against the release's SHA256SUMS.txt,
# runs `trio setup` (to ~/.local/bin), then `trio doctor`.
#
# Optional environment: TRIO_VERSION (a tag such as v0.3.0; default the latest release),
# TRIO_DOWNLOAD_BASE (where the archives are; default that release on GitHub),
# TRIO_BIN_DIR (install folder), TRIO_NO_PATH=1 (leave PATH alone).
set -eu

repo=SanjithTammana/trio
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) target=aarch64-apple-darwin ;;
  Darwin-x86_64) target=x86_64-apple-darwin ;;
  Linux-x86_64) target=x86_64-unknown-linux-gnu ;;
  Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-gnu ;;
  *) echo "trio: no release build for $(uname -s) $(uname -m); build from source (see README)" >&2; exit 1 ;;
esac
version="${TRIO_VERSION:-}"
if [ -z "$version" ]; then
  version=$(curl -fsSL "https://api.github.com/repos/$repo/releases/latest" | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1)
  [ -n "$version" ] || { echo "trio: could not find the latest release" >&2; exit 1; }
fi
base="${TRIO_DOWNLOAD_BASE:-https://github.com/$repo/releases/download/$version}"
name="trio-$version-$target"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Downloading $name.tar.gz from $base"
curl -fsSL "$base/$name.tar.gz" -o "$tmp/$name.tar.gz"
curl -fsSL "$base/SHA256SUMS.txt" -o "$tmp/SHA256SUMS.txt"
want=$(awk -v f="$name.tar.gz" '{ n = $2; sub(/^\*/, "", n); if (n == f) { print $1; exit } }' "$tmp/SHA256SUMS.txt")
[ -n "$want" ] || { echo "trio: $name.tar.gz is not listed in SHA256SUMS.txt" >&2; exit 1; }
if command -v sha256sum >/dev/null 2>&1; then got=$(sha256sum "$tmp/$name.tar.gz" | cut -d' ' -f1); else got=$(shasum -a 256 "$tmp/$name.tar.gz" | cut -d' ' -f1); fi
[ "$got" = "$want" ] || { echo "trio: checksum mismatch for $name.tar.gz: expected $want, got $got" >&2; exit 1; }
echo "Checksum ok"
tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
set -- setup
[ -n "${TRIO_BIN_DIR:-}" ] && set -- "$@" --bin-dir "$TRIO_BIN_DIR"
[ -n "${TRIO_NO_PATH:-}" ] && set -- "$@" --no-path
"$tmp/$name/trio" "$@"
echo
"$tmp/$name/trio" doctor
