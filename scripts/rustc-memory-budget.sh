# Sourced by scripts/smoke.sh and run-tests.sh: `budget_rustc_memory` puts every following cargo
# build behind scripts/rustc-memory-admission.sh, with the memory the machine has free right now as
# the budget its compiles share. Call it again before a later heavy build.
#
# 1024 MiB stay out of the budget for cargo itself and the checks that run beside a build (rustfmt
# peaked at 0.7 GiB). A KRUSTY_RUSTC_MEMORY_MIB set by the caller is kept.
rustc_memory_scripts="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rustc_memory_from_caller="${KRUSTY_RUSTC_MEMORY_MIB:-}"

budget_rustc_memory() {
  local free
  if [ -z "$rustc_memory_from_caller" ]; then
    free="$(bash "$rustc_memory_scripts/memory-workers.sh" --available --total-mib)"
    export KRUSTY_RUSTC_MEMORY_MIB=$((free > 1024 ? free - 1024 : 1))
  fi
  local wrapper="$rustc_memory_scripts/rustc-memory-admission.sh"
  if [ "${RUSTC_WRAPPER:-}" != "$wrapper" ]; then
    export KRUSTY_INNER_RUSTC_WRAPPER="${RUSTC_WRAPPER:-}"
    export RUSTC_WRAPPER="$wrapper"
  fi
}

# The harness built at KRUSTY_HARNESS_OPT_LEVEL is not what Cargo believes it built, so it is removed
# and the next run compiles it again. `<artifacts>` lists `<target> <kind> <executable>` by tabs, as
# far as the build got: a build that failed later has still left the harness behind.
drop_overridden_harness() { # <artifacts>
  [ -n "${KRUSTY_HARNESS_OPT_LEVEL:-}" ] && [ -f "$1" ] || return 0
  local harness
  while IFS= read -r harness; do
    rm -f "$harness"
  done < <(awk -F'\t' '$1 == "krusty" && $2 == "lib" { print $3 }' "$1")
}
