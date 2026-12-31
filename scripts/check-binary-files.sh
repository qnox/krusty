#!/usr/bin/env bash
# Fail when a binary file is committed that scripts/binary-files.allowlist does not list, or when
# an allowlist entry no longer names a tracked binary. Everything else is built from readable
# sources. Git's own rule decides what is binary (a NUL byte in the first 8000 bytes); an empty
# file is not binary.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
here="$root/scripts"
cd "$root"
sarif() { bash "$here/report-sarif.sh" "$@" || true; }

allowlist=${BINARY_FILES_ALLOWLIST:-scripts/binary-files.allowlist}
listed=$(sed -e 's/[[:space:]]*#.*$//' -e '/^[[:space:]]*$/d' "$allowlist" | sort)
text=$(git grep -I --name-only -e '' | sort)
tracked=$(git ls-files | sort)
# Tracked files git grep did not list as text: binary files, plus empty ones (dropped below).
found=$(comm -13 <(printf '%s\n' "$text") <(printf '%s\n' "$tracked") |
  while IFS= read -r file; do [ -s "$file" ] && printf '%s\n' "$file"; done || true)

status=0
unlisted=$(comm -13 <(printf '%s\n' "$listed") <(printf '%s\n' "$found") | sed '/^$/d')
if [ -n "$unlisted" ]; then
  echo "binary files committed without an entry in $allowlist (generate them from sources instead):" >&2
  printf '  %s\n' $unlisted >&2
  for file in $unlisted; do sarif binary-files "binary file committed without an entry in $allowlist: $file" "$file"; done
  status=1
fi
stale=$(comm -23 <(printf '%s\n' "$listed") <(printf '%s\n' "$found") | sed '/^$/d')
if [ -n "$stale" ]; then
  echo "entries in $allowlist that are not tracked binaries (remove them):" >&2
  printf '  %s\n' $stale >&2
  for file in $stale; do sarif binary-files "entry in $allowlist that is not a tracked binary: $file" "$allowlist"; done
  status=1
fi
exit "$status"
