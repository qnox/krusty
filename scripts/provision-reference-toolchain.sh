#!/usr/bin/env bash
# Sourced by run-tests.sh from the repository root when `just` is absent: provision the reference
# kotlinc and the Kotlin/Native distribution with the scripts the justfile recipes call, and export
# KRUSTY_KOTLINC and KRUSTY_KOTLIN_NATIVE. Each result is assigned in its own command so a
# provisioning failure stops a `set -e` caller instead of exporting an empty variable. The box
# corpus and plugin corpora still need `just`.
reference_version="$(scripts/select-kotlin-version.sh)"
if [ -z "${KRUSTY_KOTLINC:-}" ]; then
  kotlinc_launcher="$(scripts/provision-kotlinc.sh "$reference_version" "$PWD/target/cache/kotlinc/$reference_version")"
  export KRUSTY_KOTLINC="$kotlinc_launcher"
fi
if [ -z "${KRUSTY_KOTLIN_NATIVE:-}" ]; then
  kotlin_native_root="$(scripts/kotlin-native.sh "$reference_version" "$PWD/target/cache/kotlin-native")"
  export KRUSTY_KOTLIN_NATIVE="$kotlin_native_root"
fi
unset reference_version kotlinc_launcher kotlin_native_root
