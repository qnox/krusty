#!/usr/bin/env bash
# Samples the krusty processes of one measured corpus build. `run.sh` and `bazel.sh` source this
# file and wrap their krusty build in `sampling_start` and `sampling_finish`.
#
# With `$CORPUS_PERF` set (the `perf` command, allowed to sample every process), the build is
# sampled system-wide at a low rate, and the krusty processes' call stacks are folded into
# <logs>/<name>.krusty.folded; with `$CORPUS_FLAMEGRAPH` (inferno's `inferno-flamegraph`) also drawn
# as <logs>/<name>.krusty.svg. Sampling 99 times a second costs the build next to nothing. A
# previous run's samples and graph are removed first, so a run that is not sampled, or samples
# nothing, publishes none.
#
#   sampling_start <name> <work dir> <logs dir>
#   sampling_finish <name> <work dir> <logs dir> <krusty process name>
#
# The process name is the one the kernel reports for the compiler the build starts: the binary's
# file name, which a Gradle build runs as `krusty` and a Bazel build as `krusty.bin`. The kernel
# reports a thread that has a name of its own under that name instead, so the threads of the
# compiler's pool (`krusty-worker`, src/worker_pool.rs) are asked for beside it: a process that
# serves a whole build does nearly all of its compiling on them.

sampling_start() {
  local name=$1 work=$2 logs=$3
  rm -f "$logs/$name.krusty.folded" "$logs/$name.krusty.svg" "$logs/$name.perf.log"
  sampling_pid=
  if [ -n "${CORPUS_PERF:-}" ]; then
    $CORPUS_PERF record -a -g -F 99 -o "$work/$name.perf.data" >"$logs/$name.perf.log" 2>&1 &
    sampling_pid=$!
  fi
}

sampling_finish() {
  local name=$1 work=$2 logs=$3 process=$4
  local here
  here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
  if [ -z "${sampling_pid:-}" ]; then
    return 0
  fi
  kill -INT "$sampling_pid"
  wait "$sampling_pid" || true
  sampling_pid=
  $CORPUS_PERF script -i "$work/$name.perf.data" --comms "$process,krusty-worker" -F comm,ip,sym,dso 2>>"$logs/$name.perf.log" |
    python3 "$here/hotspots.py" fold >"$logs/$name.krusty.folded"
  rm -f "$work/$name.perf.data"
  if [ -n "${CORPUS_FLAMEGRAPH:-}" ] && [ -s "$logs/$name.krusty.folded" ]; then
    "$CORPUS_FLAMEGRAPH" --title "$name: krusty" --width 1600 "$logs/$name.krusty.folded" \
      >"$logs/$name.krusty.svg"
  fi
}
