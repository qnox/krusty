#!/usr/bin/env bash
# Make `bazel` runnable in a CI job, whatever the runner image ships.
#
# Usage: scripts/install-bazelisk.sh <version>
#
# ubuntu-latest has Bazelisk installed as `bazel`; a self-hosted image may install it as `bazelisk`,
# or not at all. A runner with neither downloads the given Bazelisk release, verified against a
# SHA-256 pinned here, and keeps it in a per-user directory for the next job.
set -euo pipefail

version="${1:?usage: install-bazelisk.sh <version>}"
if command -v bazel >/dev/null; then
  exit 0
fi

root="${KRUSTY_TOOLS_DIR:-$HOME/.cache/krusty-tools}/bazelisk"
dir="$root/$version"
mkdir -p "$dir"

if installed=$(command -v bazelisk); then
  ln -sfn "$installed" "$dir/bazel"
elif [ ! -x "$dir/bazel" ]; then
  case "$version-$(uname -m)" in
    1.31.0-x86_64) arch=amd64 sha256=37c6c243a5a0d2cb6a16a74012c108c47ae9eb5c0455251881e66e7f393a4ce1 ;;
    1.31.0-aarch64) arch=arm64 sha256=202bd85dfd6b427187ffa0cf4892dbae7796ddd37a66f69c75519260492c4aaf ;;
    *) echo "install-bazelisk: no pinned checksum for Bazelisk $version on $(uname -m); add its SHA-256 to this script" >&2; exit 1 ;;
  esac
  download="$(mktemp "$root/download.XXXXXX")"
  trap 'rm -f "$download"' EXIT
  curl --proto '=https' --tlsv1.2 -fsSL --retry 5 --retry-all-errors --connect-timeout 20 --max-time 300 \
    -o "$download" \
    "https://github.com/bazelbuild/bazelisk/releases/download/v$version/bazelisk-linux-$arch"
  actual=$(sha256sum "$download" | cut -d' ' -f1)
  if [ "$actual" != "$sha256" ]; then
    echo "install-bazelisk: Bazelisk $version has SHA-256 $actual, not the pinned $sha256" >&2
    exit 1
  fi
  chmod 755 "$download"
  mv "$download" "$dir/bazel"
fi

if [ -n "${GITHUB_PATH:-}" ]; then
  echo "$dir" >> "$GITHUB_PATH"
fi
