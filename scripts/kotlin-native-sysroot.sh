#!/usr/bin/env bash
# Install the toolchain dependency that holds one Kotlin/Native target's sysroot, where
# `krusty cinterop` and kotlinc-native look for it: `$KONAN_DATA_DIR/dependencies` (`~/.konan` by
# default). The dependency's name comes from the distribution's own konan.properties
# (`toolchainDependency.<target>`), and the archive from its `dependenciesUrl`, unless
# KRUSTY_KOTLIN_NATIVE_DEPENDENCIES names another base (a mirror).
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <kotlin-native-root> <konan-target>" >&2
  exit 2
fi
root="$1"
target="$2"
properties="$root/konan/konan.properties"
value() { grep -m1 "^$1[[:space:]]*=" "$properties" | sed 's/^[^=]*=[[:space:]]*//' | tr -d '\r'; }
dependency="$(value "toolchainDependency.$target")"
[ -n "$dependency" ] || { echo "$properties names no toolchainDependency.$target" >&2; exit 1; }
base="${KRUSTY_KOTLIN_NATIVE_DEPENDENCIES:-$(value dependenciesUrl)}"
deps="${KONAN_DATA_DIR:-$HOME/.konan}/dependencies"
if [ -d "$deps/$dependency" ]; then
  echo "$deps/$dependency"
  exit 0
fi
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
echo "downloading $dependency…" >&2
curl -fsSL --connect-timeout 30 --retry 8 --retry-max-time 300 "$base/$dependency.tar.gz" -o "$tmp/dependency.tar.gz"
mkdir -p "$deps"
tar -xzf "$tmp/dependency.tar.gz" -C "$tmp"
[ -d "$tmp/$dependency" ] || { echo "the archive holds no $dependency directory" >&2; exit 1; }
mv "$tmp/$dependency" "$deps/$dependency"
echo "$deps/$dependency"
