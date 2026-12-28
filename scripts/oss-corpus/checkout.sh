#!/usr/bin/env bash
# Checks one corpus project out at its pinned commit, applies its patch, and rewrites its Kotlin
# version pin (`<file>:<key>=<version>`, with `<version>` in `kotlin-versions`) when one is set.
# `run.sh` and `bench.sh` share it.
#
#   checkout.sh <name> <checkout dir>
#
# Fails fast: an unknown project, an invalid or unknown Kotlin version pin, a failed fetch, a
# checkout that is not the pinned commit, a patch that does not apply, or a version pin that does
# not match exactly one assignment stops it.
set -euo pipefail

name=$1
checkout=$2
here=$(cd "$(dirname "$0")" && pwd)
repo_root=$(cd "$here/../.." && pwd)
projects=${CORPUS_PROJECTS:-$here/projects.tsv}

row=$(awk -F'\t' -v name="$name" '$1 == name' "$projects")
if [ -z "$row" ]; then
  echo "unknown corpus project: $name" >&2
  exit 2
fi
IFS=$'\t' read -r _ url commit _ _ pin _ <<<"$row"

pin_file=
pin_key=
pin_version=
if [ "$pin" != - ]; then
  if [[ "$pin" != *:*=* ]]; then
    echo "$name: invalid Kotlin version pin '$pin' (expected <file>:<key>=<version> or -)" >&2
    exit 2
  fi
  pin_file=${pin%%:*}
  rest=${pin#*:}
  pin_key=${rest%%=*}
  pin_version=${rest#*=}
  if [ -z "$pin_file" ] || [ -z "$pin_key" ] || [ -z "$pin_version" ] || [[ "$pin_version" == *=* ]]; then
    echo "$name: invalid Kotlin version pin '$pin' (expected <file>:<key>=<version> or -)" >&2
    exit 2
  fi
  if ! sed 's/#.*//' "$repo_root/kotlin-versions" | awk 'NF { print $1 }' | grep -Fxq "$pin_version"; then
    echo "$name: Kotlin version '$pin_version' is not listed in kotlin-versions" >&2
    exit 2
  fi
fi

rm -rf "$checkout"
git init -q "$checkout"
git -C "$checkout" remote add origin "$url"
git -C "$checkout" fetch -q --depth 1 origin "$commit"
git -C "$checkout" checkout -q FETCH_HEAD
head=$(git -C "$checkout" rev-parse HEAD)
if [ "$head" != "$commit" ]; then
  echo "$name: checked out $head, not the pinned $commit" >&2
  exit 1
fi
if [ -f "$here/patches/$name.patch" ]; then
  # A patch for a project under a copyleft license is recorded without context lines or hunk
  # headings, so it quotes none of the project's source beyond the lines it replaces. The pinned
  # commit fixes the line numbers such a patch applies at.
  git -C "$checkout" apply --unidiff-zero "$here/patches/$name.patch"
fi
if [ -n "$pin_file" ]; then
  python3 "$here/pin.py" "$checkout/$pin_file" "$pin_key" "$pin_version"
fi
