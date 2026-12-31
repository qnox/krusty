#!/usr/bin/env bash
# Validate the intellij-community integration against the exact revision it targets.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
here="$root/scripts"
sarif() { bash "$here/report-sarif.sh" "$@" || true; }
revision=954412bd36b13c510eaa49b12000a0a2c39bde17
patches=("$root"/tools/krusty-bazel/intellij/*.patch)
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT

# The files the patches apply to, pinned by content: a revision never changes, so a copy whose
# SHA-256 matches is the file. They are kept in a directory the workflow caches, and a copy that is
# already there is not downloaded again.
cache="${KRUSTY_TOOLS_DIR:-$HOME/.cache/krusty-tools}/intellij-community/$revision"
declare -A sha256=(
  [build/jvm-rules/MODULE.bazel]=c9fb4c2df2a9d2390c2301073b52f12d1f233ce73caff3a65cd5c660d1bd7ac6
  [build/jvm-rules/BUILD.bazel]=4b1e85a50e7f5c4e8514b55c7152f3af93bda934507cd8697d67f57669310c69
  [build/jvm-rules/rules/common-attrs.bzl]=0b2f925409b7716807c057e678f1ff126d2d784f6dd0f0f4a0975246695a4531
  [build/jvm-rules/rules/impl/compile.bzl]=04a232a661c124679b845eddf1db2b472a93501b33dfa138b2a01109966b9a61
  [lib/BUILD.bazel]=abd674086d35f3b247a3b2b28205a5a7dd0d50c621566d3cdced335b7bc30a70
  [lib/MODULE.bazel]=883e3457fb280b3a65e0ec717929e25f70487f45c8c49a3e6774c9677a52ade6
  [MODULE.bazel.lock]=7f794abf147a86e944a5a7d811885da7e3a6a4304a19d3602f67664071121912
)

has_pinned_content() {
  [ -f "$1" ] && [ "$(sha256sum "$1" | awk '{print $1}')" = "$2" ]
}

download() {
  local path="$1" expected="${sha256[$1]}" cached="$cache/$1"
  if ! has_pinned_content "$cached" "$expected"; then
    mkdir -p "$(dirname "$cached")"
    local part="$cached.part.$$"
    # GitHub answers a burst of requests with 429; curl retries it, so wait between attempts.
    curl --proto '=https' --tlsv1.2 -fsSL --retry 5 --retry-delay 10 --retry-all-errors \
      "https://raw.githubusercontent.com/JetBrains/intellij-community/$revision/$path" \
      -o "$part"
    if ! has_pinned_content "$part" "$expected"; then
      rm -f "$part"
      echo "check-intellij-patch: $path at $revision does not match its pinned SHA-256 $expected" >&2
      sarif intellij-patch "check-intellij-patch: $path at $revision does not match its pinned SHA-256 $expected" scripts/check-intellij-patch.sh
      return 1
    fi
    mv "$part" "$cached"
  fi
  mkdir -p "$(dirname "$scratch/$path")"
  cp "$cached" "$scratch/$path"
}

# build/jvm-rules/MODULE.bazel first, so a refusal names it (scripts/test-check-intellij-patch.sh).
download build/jvm-rules/MODULE.bazel
for path in "${!sha256[@]}"; do
  [ "$path" = build/jvm-rules/MODULE.bazel ] || download "$path"
done

git -C "$scratch" init -q
# In name order, as the corpus and scripts/intellij-krusty.sh apply them.
for patch in "${patches[@]}"; do
  git -C "$scratch" apply --check "$patch"
  git -C "$scratch" apply "$patch"
done

# The build compiles with Kotlin 2.4.21 exactly: no artifact of the revision's 2.4.21-RC is left.
if grep -rlF '2.4.21-RC' "$scratch" --exclude-dir=.git; then
  echo "check-intellij-patch: the files above still name Kotlin 2.4.21-RC" >&2
  sarif intellij-patch "check-intellij-patch: the patched files still name Kotlin 2.4.21-RC" tools/krusty-bazel/intellij
  exit 1
fi

compile="$scratch/build/jvm-rules/rules/impl/compile.bzl"
grep -Fxq '        (javaCount == 0 or len(srcs.kt) > 0) and' "$compile"
grep -Fxq '        not plugins.stubs_phase and' "$compile"
grep -Fxq '        all([id == "org.jetbrains.kotlin.kotlin-serialization-compiler-plugin" for id in plugins.compile_phase.classpath])' "$compile"
grep -Fxq '            mnemonic = "KrustyCompile",' "$compile"
grep -Fxq '            mnemonic = "JvmCompile",' "$compile"
