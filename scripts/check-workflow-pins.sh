#!/usr/bin/env bash
# The two pin checks of the lint job, shared by CI and scripts/smoke.sh so that one definition
# decides what a workflow may name.
#
#   scripts/check-workflow-pins.sh actions   every `uses:` names a full commit SHA
#   scripts/check-workflow-pins.sh jdks      every `java-version:` names an exact build
#   scripts/check-workflow-pins.sh           both
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
here="$root/scripts"
cd "$root"
sarif() { bash "$here/report-sarif.sh" "$@" || true; }
# Each `<file>:<line>: <text>` finding as a SARIF result at that line.
findings() {
  local check=$1 why=$2 finding
  while IFS= read -r finding; do
    [[ $finding =~ ^([^:]+):([0-9]+):[[:space:]]*(.*)$ ]] || continue
    sarif "$check" "$why: ${BASH_REMATCH[3]}" "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}"
  done
}

# A tag can be moved to other code after review; a commit cannot. Dependabot advances the pins.
actions() {
  # A `./` action lives in this repository, at the commit that is checked out, so it has no tag to move.
  local unpinned
  if unpinned=$(grep -rnE '^ *(- )?uses: ' .github/workflows | grep -vE 'uses: (\./[^ ]*|[^ ]+@[0-9a-f]{40})( |$)'); then
    printf '%s\n' "$unpinned"
    echo "pin each action above to a full commit SHA, with its version as a comment" >&2
    findings action-pins "an action not pinned to a full commit SHA" <<<"$unpinned"
    return 1
  fi
}

# A bare major resolves differently by pool: a runner keeps the build already in its tool cache,
# while a GitHub-hosted runner downloads Azul's newest. The kotlinc reference caches are keyed by
# the producing JDK, so a cache saved on one pool then misses on the other.
jdks() {
  local status=0 said
  said=$(python3 -I - .github/workflows/*.yml 2>&1 <<'PY'
import re, sys
bad = []
for path in sys.argv[1:]:
    block = False
    for n, line in enumerate(open(path), 1):
        single = re.match(r"\s*java-version:\s*(?!\|)(\S+)", line)
        if re.match(r"\s*java-version:\s*\|\s*$", line):
            block = True
            continue
        item = re.match(r"\s+([^\s:#]+)\s*$", line) if block else None
        if not item:
            block = False
        value = (single or item)
        if value and not re.fullmatch(r"['\"]?\d+\.\d+\.\d+\+[\d.]+['\"]?", value.group(1)):
            bad.append(f"{path}:{n}: {line.strip()}")
if bad:
    print("\n".join(bad), file=sys.stderr)
    print("name each JDK by its exact build, as setup-java resolves it (major.minor.patch+build)", file=sys.stderr)
    sys.exit(1)
PY
) || status=$?
  [ -z "$said" ] || printf '%s\n' "$said" >&2
  [ "$status" -eq 0 ] || findings jdk-pins "a JDK not named by its exact build" <<<"$said"
  return "$status"
}

case "${1:-all}" in
  actions) actions ;;
  jdks) jdks ;;
  all) actions && jdks ;;
  *) echo "usage: $0 [actions|jdks]" >&2; exit 2 ;;
esac
