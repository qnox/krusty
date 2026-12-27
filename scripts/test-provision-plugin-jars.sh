#!/usr/bin/env bash
# Offline test of scripts/provision-plugin-jars.sh: a stub `curl` stands in for Maven Central.
# Every `klib-runtime` line of every plugin corpus must be fetched for the host's Kotlin/Native
# target and both Wasm targets, and a refused download must fail the script naming its URL.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin" "$work/deps" "$work/home"
cat > "$work/bin/curl" <<'STUB'
#!/usr/bin/env bash
out=""; url=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    -w) shift 2 ;;
    --retry | --retry-delay | --connect-timeout | --max-time) shift 2 ;;
    -*) shift ;;
    *) url="$1"; shift ;;
  esac
done
echo "$url" >> "$STUB_LOG"
if [[ -n "${STUB_REFUSE:-}" && "$url" == *"$STUB_REFUSE"* ]]; then
  printf 429
  exit 0
fi
printf stub > "$out"
printf 200
STUB
chmod +x "$work/bin/curl"
export STUB_LOG="$work/requests" HOME="$work/home" KRUSTY_DEPS_CACHE="$work/deps"
: > "$STUB_LOG"
PATH="$work/bin:$PATH" bash "$root/scripts/provision-plugin-jars.sh" 2.4.21 > /dev/null 2>&1 || true
for artifact in kotlinx-serialization-core kotlinx-serialization-json atomicfu; do
  for suffix in wasm-js wasm-wasi; do
    ls "$work/deps" | grep -qx "$artifact-$suffix-.*\.klib" \
      || { echo "missing $artifact-$suffix KLIB: $(ls "$work/deps")" >&2; exit 1; }
  done
  ls "$work/deps" | grep -qE "^$artifact-linux(x64|arm64)-.*\.klib$" \
    || { echo "missing the host's $artifact KLIB: $(ls "$work/deps")" >&2; exit 1; }
done
# The Compose plugin's relocated build, which kotlinc-native loads, is fetched with the other jars.
ls "$work/deps" | grep -qx 'kotlin-compose-compiler-plugin-embeddable-2.4.21\.jar' \
  || { echo "missing the native plugin jar: $(ls "$work/deps")" >&2; exit 1; }
# A Google runtime comes from Google's Maven, for the host and wasm-js only: it has no wasm-wasi KLIB.
grep -qx 'https://dl.google.com/android/maven2/androidx/compose/runtime/runtime-wasm-js/[^/]*/runtime-wasm-js-[^/]*\.klib' "$STUB_LOG" \
  || { echo "the Compose runtime wasm-js KLIB was not fetched from Google's Maven: $(cat "$STUB_LOG")" >&2; exit 1; }
if grep -q 'runtime-wasm-wasi\|collection-wasm-wasi' "$STUB_LOG"; then
  echo "a wasm-wasi KLIB was requested for a Google runtime" >&2; exit 1
fi
echo "provision-plugin-jars fetches each klib-runtime for the host native target and both wasm targets"

# A repository override carries every Maven Central download (Google's Maven stays as it is).
rm -rf "$work/deps"; mkdir "$work/deps"; : > "$STUB_LOG"
PATH="$work/bin:$PATH" KRUSTY_MAVEN_REPOSITORY=https://cache.example/maven \
  bash "$root/scripts/provision-plugin-jars.sh" 2.4.21 > /dev/null 2>&1 || true
[ -s "$STUB_LOG" ] || { echo "no download was requested" >&2; exit 1; }
bypassing="$(grep -v -e '^https://cache.example/maven/' -e '^https://dl.google.com/android/maven2/' "$STUB_LOG" || true)"
[ -z "$bypassing" ] || { printf 'a download bypassed KRUSTY_MAVEN_REPOSITORY:\n%s\n' "$bypassing" >&2; exit 1; }
echo "provision-plugin-jars sends every download through KRUSTY_MAVEN_REPOSITORY"

# A refused jar download fails the script naming its URL and the status the repository answered.
rm -rf "$work/deps"; mkdir "$work/deps"; : > "$STUB_LOG"
refusal="$(PATH="$work/bin:$PATH" STUB_REFUSE=kotlin-power-assert-compiler-plugin-embeddable \
  bash "$root/scripts/provision-plugin-jars.sh" 2.4.21 2>&1 >/dev/null || true)"
printf '%s\n' "$refusal" | grep -q 'kotlin-power-assert-compiler-plugin-embeddable-2.4.21.jar answered 429$' \
  || { echo "a refused jar did not report its status: $refusal" >&2; exit 1; }
printf '%s\n' "$refusal" | grep -q '^cannot fetch .*kotlin-power-assert-compiler-plugin-embeddable-2.4.21.jar$' \
  || { echo "a refused jar was not named: $refusal" >&2; exit 1; }
echo "provision-plugin-jars reports the status of a refused jar"
