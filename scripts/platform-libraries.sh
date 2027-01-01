#!/usr/bin/env bash
# Make krusty's platform libraries for one Kotlin release. Nothing they make is checked in.
#
#   scripts/platform-libraries.sh make <kotlin-version> <krusty> <kotlin-native-root> <out-dir>
#
# Every library is built with -Xskip-def-code: the code of a `.def` file is left out, so the
# result does not depend on a C compiler on the build machine.
# For every platform library and target listed below, `krusty cinterop` builds the library from the
# distribution's own `.def` file under the stock module name. The signatures Kotlin/Native's
# library declares and krusty's first build does not (`klib dump-metadata-signatures`, `comm -23`)
# are then recorded in a second, packed build, so a library body that calls one is declined by
# name. The result is `<out-dir>/<kotlin-version>/<target>/<module>.klib`, the directory the
# compiler reads (crates/krusty-native/src/platform_libraries/prebuilt.rs).
set -euo pipefail

if [ "$#" -ne 5 ]; then
  echo "usage: $0 make <kotlin-version> <krusty> <kotlin-native-root> <out-dir>" >&2
  exit 2
fi
mode="$1"
version="$2"
krusty="$3"
root="$4"
dir="$5"

# A library records the Kotlin release it was built for, which krusty takes from here.
export KRUSTY_LANGUAGE_VERSION="$version"

# The libraries krusty makes, as `<target> <def name>` pairs. One a library depends on comes first.
libraries=(
  "linux_x64 posix"
  "linux_x64 iconv"
  "linux_x64 linux"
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
    # A library the .def file depends on (`depends = posix`) is one made earlier in this list.
    local dependencies=()
    while read -r dependency; do
      dependencies+=(-library "$out/$version/$target/org.jetbrains.kotlin.native.platform.$dependency.klib")
    done < <(sed -n 's/^depends *= *//p' "$def" | tr ' ' '\n' | sed '/^$/d')
    "$krusty" cinterop -def "$def" -target "$target" -Xmodule-name "$module" \
      -Xdisable-experimental-annotation -Xskip-def-code -nopack \
      ${dependencies[@]+"${dependencies[@]}"} -o "$first"
    declared_signatures "$root" "$stock" | LC_ALL=C sort -u > "$first.stock"
    declared_signatures "$root" "$first" | LC_ALL=C sort -u > "$first.krusty"
    LC_ALL=C comm -23 "$first.stock" "$first.krusty" > "$first.stock-only"
    mkdir -p "$out/$version/$target"
    "$krusty" cinterop -def "$def" -target "$target" -Xmodule-name "$module" \
      -Xdisable-experimental-annotation -Xskip-def-code \
      ${dependencies[@]+"${dependencies[@]}"} -Xstock-only-signatures "$first.stock-only" \
      -o "$out/$version/$target/$module.klib"
  done
}

case "$mode" in
  make)
    make "$dir"
    ;;
  *)
    echo "usage: $0 make <kotlin-version> <krusty> <kotlin-native-root> <out-dir>" >&2
    exit 2
    ;;
esac
