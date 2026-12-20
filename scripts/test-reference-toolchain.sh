#!/usr/bin/env bash
# The version selection and the just-free provisioning that run-tests.sh sources, exercised against
# a disposable manifest and stub provisioners.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
mkdir -p "$fixture/scripts"
for s in select-kotlin-version max-kotlin-version sort-kotlin-versions provision-reference-toolchain; do
  cp "$repo/scripts/$s.sh" "$fixture/scripts/"
done
printf '# supported\n2.4.21 1\n2.5.0 2\n2.6.0-RC2 3\n' > "$fixture/kotlin-versions"

failures=0
fail() { echo "FAIL: $*" >&2; failures=$((failures + 1)); }
select_in_fixture() { (cd "$fixture" && env -u KRUSTY_LANGUAGE_VERSION "$@" scripts/select-kotlin-version.sh); }

# The default is the newest stable entry; an RC that sorts last is not picked.
[ "$(select_in_fixture)" = 2.5.0 ] || fail "default is not the newest stable entry"
# An override is accepted only as an exact manifest entry.
[ "$(select_in_fixture KRUSTY_LANGUAGE_VERSION=2.4.21)" = 2.4.21 ] || fail "exact override rejected"
[ "$(select_in_fixture KRUSTY_LANGUAGE_VERSION=2.6.0-RC2)" = 2.6.0-RC2 ] || fail "exact pre-release override rejected"
for bad in 2.6.0 2.4 2.5.0-RC2 2.4.2; do
  if err=$(select_in_fixture KRUSTY_LANGUAGE_VERSION=$bad 2>&1 >/dev/null); then
    fail "override $bad accepted"
  elif [[ $err != *"supported: 2.4.21 2.5.0 2.6.0-RC2"* ]]; then
    fail "override $bad did not list the supported versions: $err"
  fi
done

# Provisioning exports both variables from the provisioners' output...
stub() { printf '#!/usr/bin/env bash\n%s\n' "$2" > "$fixture/scripts/$1"; chmod +x "$fixture/scripts/$1"; }
stub provision-kotlinc.sh 'echo "kotlinc-$1"'
stub kotlin-native.sh 'echo "native-$1"'
out=$(cd "$fixture" && env -u KRUSTY_KOTLINC -u KRUSTY_KOTLIN_NATIVE -u KRUSTY_LANGUAGE_VERSION bash -c 'set -e; source scripts/provision-reference-toolchain.sh; echo "$KRUSTY_KOTLINC $KRUSTY_KOTLIN_NATIVE"')
[ "$out" = "kotlinc-2.5.0 native-2.5.0" ] || fail "provisioned exports: $out"
# ...skips what the environment already names...
out=$(cd "$fixture" && env -u KRUSTY_KOTLIN_NATIVE -u KRUSTY_LANGUAGE_VERSION KRUSTY_KOTLINC=/x bash -c 'set -e; source scripts/provision-reference-toolchain.sh; echo "$KRUSTY_KOTLINC $KRUSTY_KOTLIN_NATIVE"')
[ "$out" = "/x native-2.5.0" ] || fail "explicit KRUSTY_KOTLINC overridden: $out"
# ...and a provisioning failure stops a `set -e` caller before anything is exported.
for failing in provision-kotlinc.sh kotlin-native.sh; do
  stub provision-kotlinc.sh 'echo kotlinc'
  stub kotlin-native.sh 'echo native'
  stub "$failing" 'echo partial; exit 1'
  if (cd "$fixture" && env -u KRUSTY_KOTLINC -u KRUSTY_KOTLIN_NATIVE -u KRUSTY_LANGUAGE_VERSION bash -c 'set -e; source scripts/provision-reference-toolchain.sh; echo continued') >/dev/null 2>&1; then
    fail "$failing failure did not stop the run"
  fi
done

if [ "$failures" -ne 0 ]; then
  echo "reference toolchain: $failures failed assertions" >&2
  exit 1
fi
echo "reference toolchain: all assertions passed"
