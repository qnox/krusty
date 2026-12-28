#!/usr/bin/env bash
# Exercise scripts/smoke-preflight.sh: a shallow clone is completed or refused, and a missing tool
# or JDK is named before anything runs.
set -euo pipefail

# Hooks export repository-local settings that override even `git -C`.
while IFS= read -r variable; do
  unset "$variable"
done < <(git rev-parse --local-env-vars)

# The cases set what they read; a caller's own settings must not answer for them.
unset KRUSTY_NODE JAVA_HOME KRUSTY_REF_JAVA_HOME KRUSTY_SURVEY_JDK_MODULES

scripts="$(cd "$(dirname "$0")" && pwd)"
fixture=$(mktemp -d)
trap 'rm -rf "${fixture:?}"' EXIT

failures=0
fail() {
  echo "FAIL: $*" >&2
  failures=$((failures + 1))
}

git init -q -b master "$fixture/origin"
for i in 1 2 3; do
  git -C "$fixture/origin" -c user.name=fixture -c user.email=fixture@example.invalid \
    commit -q --allow-empty -m "$i"
done

# preflight <directory> <command...>: a preflight function, run in that directory.
preflight() {
  local directory=$1
  shift
  (cd "$directory" && bash -c 'set -euo pipefail; source "$1/smoke-preflight.sh"; shift; "$@"' \
    preflight "$scripts" "$@") >"$fixture/output" 2>&1
}

git clone -q --depth 1 "file://$fixture/origin" "$fixture/shallow"
preflight "$fixture/shallow" require_full_history || fail "a shallow clone is completed"
[ "$(git -C "$fixture/shallow" rev-list --count HEAD)" = 3 ] || fail "the history is complete"

git clone -q --depth 1 "file://$fixture/origin" "$fixture/cut-off"
git -C "$fixture/cut-off" remote set-url origin "file://$fixture/nowhere"
status=0
preflight "$fixture/cut-off" require_full_history || status=$?
[ "$status" = 2 ] || fail "a clone that cannot be completed stops the run: got $status"
grep -q 'git fetch --unshallow origin' "$fixture/output" || fail "it says what to run"

# A PATH with nothing on it but bash and what the script needs to start.
mkdir -p "$fixture/bin" "$fixture/jdk/lib"
for tool in bash dirname uname; do ln -s "$(command -v "$tool")" "$fixture/bin/$tool"; done
status=0
PATH="$fixture/bin" preflight "$fixture" require_smoke_tools jvm || status=$?
[ "$status" = 2 ] || fail "missing tools stop the run: got $status"
grep -qx 'smoke:   just' "$fixture/output" || fail "a missing tool is named"
! grep -qx 'smoke:   node' "$fixture/output" || fail "Node.js is not needed without a Wasm lane"
PATH="$fixture/bin" preflight "$fixture" require_smoke_tools "jvm wasm-js" || true
grep -qx 'smoke:   node' "$fixture/output" || fail "a Wasm lane needs Node.js"

for tool in cargo just jq git curl python3; do
  printf '#!/usr/bin/env bash\nexit 0\n' >"$fixture/bin/$tool"
  chmod +x "$fixture/bin/$tool"
done
status=0
PATH="$fixture/bin" preflight "$fixture" require_smoke_tools jvm || status=$?
[ "$status" = 2 ] || fail "a missing JDK stops the run: got $status"
grep -q 'JAVA_HOME is not set' "$fixture/output" || fail "the missing JDK is explained"
: >"$fixture/jdk/lib/modules"
JAVA_HOME="$fixture/jdk" PATH="$fixture/bin" preflight "$fixture" require_smoke_tools jvm ||
  fail "a machine with every tool and a JDK passes"

if ((failures)); then
  echo "$failures smoke-preflight check(s) failed" >&2
  exit 1
fi
echo "smoke-preflight: all checks passed"
