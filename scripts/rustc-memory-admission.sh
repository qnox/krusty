#!/usr/bin/env bash
# A `RUSTC_WRAPPER` that starts a compile only when its peak memory fits beside the compiles
# already running, so a build never adds up to more than the machine holds.
#
# Cargo bounds how many rustc processes run, not what they weigh, and krusty's weigh between
# 0.1 and 13 GiB. No job count fits both: four jobs ran the unit-test harness beside the e2e
# binary and krusty-jvm's harness and the kernel killed one, one job would compile everything else
# one core at a time.
#
# Each compile records its expected peak (rustc-peaks below) in a ledger shared by every build on
# the machine, and waits while the sum would exceed KRUSTY_RUSTC_MEMORY_MIB. A compile that does
# not fit even alone still runs, alone. While it waits it lends its job token back to Cargo's
# jobserver, so the compiles it waits for keep every core. rustc holds its ledger entry open, and
# the kernel drops the lock with the process, so a killed build leaves nothing stale.
#
# Without KRUSTY_RUSTC_MEMORY_MIB, or without `flock`, rustc runs at once. A wrapper this one
# displaced (sccache) is passed on in KRUSTY_INNER_RUSTC_WRAPPER. Unlike RUSTC_WORKSPACE_WRAPPER,
# RUSTC_WRAPPER is not part of Cargo's artifact identity: builds with and without it share a target.
# Set up by scripts/rustc-memory-budget.sh; tested by scripts/test-rustc-memory-admission.sh.
set -euo pipefail

run_rustc() {
  exec ${KRUSTY_INNER_RUSTC_WRAPPER:+"$KRUSTY_INNER_RUSTC_WRAPPER"} "$@"
}

budget=${KRUSTY_RUSTC_MEMORY_MIB:-}
[[ -n $budget ]] && command -v flock >/dev/null 2>&1 || run_rustc "$@"

crate= test= link=
args=("$@")
for ((i = 1; i < ${#args[@]}; i++)); do
  case ${args[i]} in
    --test) test=-test ;;
    --emit=*link*) link=1 ;;
    *)
      case ${args[i - 1]} in
        --crate-name) crate=${args[i]} ;;
        --emit) [[ ${args[i]} != *link* ]] || link=1 ;;
      esac
      ;;
  esac
done
# Cargo's questions about the compiler compile nothing.
[[ -n $crate && $crate != ___ ]] || run_rustc "$@"
mode=build
[[ -n $link ]] || mode=check

# rustc-peaks: peak resident MiB of one rustc, rounded up from measurements on a 4-CPU host.
# `build` is the gate profile's code generation; `check` is clippy's, which emits metadata only.
# Re-measure with `/usr/bin/time -v` (or getrusage in a wrapper) when a crate has grown or split.
case ${CARGO_PKG_NAME:-}:$crate:$mode$test in
  krusty:krusty:build-test) peak=13568 ;;
  krusty:krusty:build) peak=7168 ;;
  krusty:krusty:check-test) peak=6144 ;;
  krusty:krusty:check) peak=4352 ;;
  krusty:e2e:build-test) peak=3840 ;;
  krusty:e2e:check-test) peak=2304 ;;
  krusty-jvm:krusty_jvm:build-test) peak=2304 ;;
  krusty-jvm:krusty_jvm:build) peak=1792 ;;
  krusty-lsp:krusty_lsp:build-test) peak=1664 ;;
  cranelift-codegen:cranelift_codegen:build) peak=1536 ;;
  krusty:conformance:build-test) peak=1280 ;;
  krusty-native:krusty_native:build-test) peak=1216 ;;
  krusty-native:krusty_native:build) peak=1088 ;;
  krusty-jvm:krusty_jvm:check*) peak=1088 ;;
  *) peak=896 ;;
esac

# The unit-test harness is compiled without incremental state. From scratch it peaks at 13346 MiB;
# rebuilding it over a previous incremental session loads that session's dependency graph too and
# passed 13.6 GiB, over the 13.7 GiB a 16 GiB sandbox allows one command. Dropped here and not with
# CARGO_INCREMENTAL, so every other crate keeps its sessions and Cargo's fingerprints do not change.
command=("$@")
if [[ ${CARGO_PKG_NAME:-}:$crate:$mode$test == krusty:krusty:build-test ]]; then
  kept=()
  for argument in "${command[@]}"; do
    if [[ $argument == incremental=* && ${kept[-1]:-} == -C ]]; then
      unset 'kept[-1]'
    elif [[ $argument != -Cincremental=* ]]; then
      kept+=("$argument")
    fi
  done
  command=("${kept[@]}")
  # At the gate profile's opt-level 2 the harness alone peaks at 13436 MiB, too close to that cap;
  # unoptimized it peaks at 11035. KRUSTY_HARNESS_OPT_LEVEL picks its level (scripts/smoke.sh does);
  # the library the corpus and e2e tests run is not touched. Cargo does not see this, so whoever
  # sets it also removes the harness afterwards.
  if [[ -n ${KRUSTY_HARNESS_OPT_LEVEL:-} ]]; then
    for i in "${!command[@]}"; do
      case ${command[i]} in
        opt-level=?) command[i]=opt-level=$KRUSTY_HARNESS_OPT_LEVEL ;;
        -Copt-level=?) command[i]=-Copt-level=$KRUSTY_HARNESS_OPT_LEVEL ;;
      esac
    done
  fi
fi

ledger=${KRUSTY_RUSTC_LEDGER:-${XDG_RUNTIME_DIR:-/tmp}/krusty-rustc-memory}
mkdir -p "$ledger"
# Every descriptor this opens is one bash picks among the free ones: Cargo's jobserver arrives on
# inherited descriptors with any small number.
exec {admission}>>"$ledger/.admission"

# Takes a place in the ledger if the running compiles leave room for this one.
admit() {
  local entry held=0
  flock "$admission"
  for entry in "$ledger"/rustc.*; do
    [[ -e $entry ]] || continue
    # An entry nothing holds a lock on belongs to a compile that has ended.
    if flock -n "$entry" true; then
      rm -f "$entry"
    else
      held=$((held + $(<"$entry")))
    fi
  done
  if ((held > 0 && held + peak > budget)); then
    flock -u "$admission"
    return 1
  fi
  echo "$peak" >"$ledger/.$$"
  # The descriptor stays open in rustc: the entry is held for as long as rustc runs.
  exec {held_entry}<"$ledger/.$$"
  flock "$held_entry"
  mv "$ledger/.$$" "$ledger/rustc.$$"
  flock -u "$admission"
}

# Cargo's jobserver (`R,W` descriptors or `fifo:PATH`), if this process was given a usable one.
jobserver_read= jobserver_write=
jobserver=${CARGO_MAKEFLAGS:-}
if [[ $jobserver =~ --jobserver-auth=fifo:([^[:space:]]+) ]]; then
  if [[ -p ${BASH_REMATCH[1]} ]]; then
    exec {jobserver_read}<>"${BASH_REMATCH[1]}"
    jobserver_write=$jobserver_read
  fi
elif [[ $jobserver =~ --jobserver-auth=([0-9]+),([0-9]+) ]]; then
  if { true <&"${BASH_REMATCH[1]}" && true >&"${BASH_REMATCH[2]}"; } 2>/dev/null; then
    jobserver_read=${BASH_REMATCH[1]} jobserver_write=${BASH_REMATCH[2]}
  fi
fi

if ! admit; then
  [[ -z $jobserver_write ]] || printf '|' >&"$jobserver_write"
  until admit; do sleep "${KRUSTY_RUSTC_ADMISSION_POLL_SECONDS:-1}"; done
  # `head` rather than `read`: it leaves a non-blocking jobserver's mode alone.
  if [[ -n $jobserver_read ]]; then
    until [[ $(head -c1 <&"$jobserver_read" 2>/dev/null | wc -c) -eq 1 ]]; do sleep 0.1; done
  fi
fi
exec {admission}>&-
run_rustc "${command[@]}"
