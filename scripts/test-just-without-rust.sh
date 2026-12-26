#!/usr/bin/env bash
# `just version` is read by jobs that only verify and unpack a built distribution, on runners with
# no Rust toolchain. Loading the justfile must not run the Rust toolchain probes of the `push`
# module, so with only the tools the probes need on PATH the recipe still prints the version.
set -euo pipefail

while IFS= read -r variable; do
  unset "$variable"
done < <(git rev-parse --local-env-vars)

repo=$(cd "$(dirname "$0")/.." && pwd)
bin=$(mktemp -d)
trap 'rm -rf "$bin"' EXIT
for tool in just bash sh git env sort sed cat grep tr head tail cut awk sha256sum dirname basename mkdir rm date uname xargs wc ls sleep tee find expr; do
  path=$(command -v "$tool" || true)
  [ -n "$path" ] && ln -s "$path" "$bin/$tool"
done

if PATH=$bin command -v rustc >/dev/null; then
  echo "rustc is on the restricted PATH: the test would prove nothing" >&2
  exit 1
fi

version=$(cd "$repo" && PATH=$bin just version)
case "$version" in
  [0-9]*.[0-9]*) echo "just version without rustc: $version" ;;
  *) echo "unexpected version output: $version" >&2; exit 1 ;;
esac
