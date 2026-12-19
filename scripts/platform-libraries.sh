#!/usr/bin/env bash
# Make krusty's platform libraries for one Kotlin release, or check the carried ones are what this
# makes.
#
#   scripts/platform-libraries.sh make  <kotlin-version> <krusty> <kotlin-native-root> <out-dir>
#   scripts/platform-libraries.sh check <kotlin-version> <krusty> <kotlin-native-root> <carried-dir>
#
# For every platform library and target listed below, `krusty cinterop` builds the library from the
# distribution's own `.def` file under the stock module name. The signatures Kotlin/Native's
# library declares and krusty's first build does not (`klib dump-metadata-signatures`, `comm -23`)
# are then recorded in a second, packed build, so a library body that calls one is declined by
# name. The result is `<out-dir>/<kotlin-version>/<target>/<module>.klib`, the bytes the compiler
# carries (crates/krusty-native/src/platform_libraries/prebuilt.rs).
#
# `check` makes them in a scratch directory and fails unless every carried library under
# `<carried-dir>/<kotlin-version>` is byte-for-byte what it made, and nothing is made that is not
# carried. A release krusty carries no libraries for has nothing to check.
set -euo pipefail

if [ "$#" -ne 5 ]; then
  echo "usage: $0 make|check <kotlin-version> <krusty> <kotlin-native-root> <dir>" >&2
  exit 2
fi
mode="$1"
version="$2"
krusty="$3"
root="$4"
dir="$5"

# The libraries krusty carries, as `<target> <def name>` pairs.
libraries=(
  "linux_x64 posix"
  "linux_x64 iconv"
)

# The signatures a library declares, one per line, read with the tool the release ships: Kotlin 2.4
# names it `dump-metadata-signatures`; 2.5 renamed it `dump-signatures`, whose `// Declared` section
# is the same list (its `// Imported` section is not comparable, krusty builds in direct mode). Any
# other release is refused until its tool is named here.
declared_signatures() {
  local root="$1" library="$2"
  case "$version" in
    2.4.*)
      "$root/bin/klib" dump-metadata-signatures "$library"
      ;;
    2.5.*)
      "$root/bin/klib" dump-signatures "$library" |
        awk '/^\/\/ Imported signatures/ { exit } /^\/\// { next } NF { print }'
      ;;
    *)
      echo "no signature dump tool is named for Kotlin $version in $0" >&2
      return 1
      ;;
  esac
}

make() {
  local out="$1" work
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' RETURN
  for library in "${libraries[@]}"; do
    read -r target name <<< "$library"
    local module="org.jetbrains.kotlin.native.platform.$name"
    local def="$root/konan/platformDef/$target/$name.def"
    local stock="$root/klib/platform/$target/$module"
    local first="$work/$target-$name"
    "$krusty" cinterop -def "$def" -target "$target" -Xmodule-name "$module" -nopack -o "$first"
    declared_signatures "$root" "$stock" | LC_ALL=C sort -u > "$first.stock"
    declared_signatures "$root" "$first" | LC_ALL=C sort -u > "$first.krusty"
    LC_ALL=C comm -23 "$first.stock" "$first.krusty" > "$first.stock-only"
    mkdir -p "$out/$version/$target"
    "$krusty" cinterop -def "$def" -target "$target" -Xmodule-name "$module" \
      -Xstock-only-signatures "$first.stock-only" -o "$out/$version/$target/$module.klib"
  done
}

case "$mode" in
  make)
    make "$dir"
    ;;
  check)
    if [ ! -d "$dir/$version" ]; then
      echo "krusty carries no platform libraries for $version"
      exit 0
    fi
    made="$(mktemp -d)"
    trap 'rm -rf "$made"' EXIT
    make "$made"
    if ! diff -r "$made/$version" "$dir/$version"; then
      echo "the carried platform libraries for $version are not what scripts/platform-libraries.sh makes;" >&2
      echo "run \`just platform-libraries $version\` and commit the result" >&2
      exit 1
    fi
    ;;
  *)
    echo "usage: $0 make|check <kotlin-version> <krusty> <kotlin-native-root> <dir>" >&2
    exit 2
    ;;
esac
