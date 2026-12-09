#!/usr/bin/env bash
# Sample where a CI job's krusty code spends its CPU time.
#
#   ci-perf.sh start <dir>          check that perf can sample here and enable sampling for the job
#   ci-perf.sh stop <dir> <name>    fold the samples taken since into <dir>/<name>.folded
#
# With sampling enabled (KRUSTY_CI_PERF_DIR in the job's environment), `run_with_deadline`
# (test-deadline.sh), which runs every test binary of a lane, wraps its command in
# `perf record -e cpu-clock:u` at a low rate. That samples the command and every process it
# spawns, in user space, which the default `perf_event_paranoid` of a CI runner allows without root.
# The folded stacks keep only the samples with a frame in a krusty binary (the compiler, the e2e and
# the conformance test binaries), so the JVM and kotlinc started beside them do not appear. The
# svg and hotspot summary are drawn by the `flamegraphs` job, not in the lane. Sampling is best
# effort: a runner without a working `perf` says so and the job carries on unsampled.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
krusty_objects='/(krusty|e2e-bin|conformance-bin)$'

notice() { echo "ci-perf: $*" >&2; }

start() {
    local dir=$1
    mkdir -p "$dir"
    rm -f "$dir"/*.data "$dir/perf.log"
    if ! command -v perf > /dev/null; then
        notice "perf is not installed on this runner; the job is not sampled"
        return 0
    fi
    if ! perf record -q -e cpu-clock:u -o "$dir/probe.data" -- true > "$dir/perf.log" 2>&1; then
        notice "perf cannot sample here ($(tail -n 1 "$dir/perf.log")); the job is not sampled"
        rm -f "$dir/probe.data"
        return 0
    fi
    rm -f "$dir/probe.data"
    [ -z "${GITHUB_ENV:-}" ] || echo "KRUSTY_CI_PERF_DIR=$dir" >> "$GITHUB_ENV"
    notice "sampling krusty processes into $dir"
}

stop() {
    local dir=$1 name=$2
    rm -f "$dir/$name.folded"
    local -a recordings=()
    shopt -s nullglob
    recordings=("$dir"/*.data)
    [ "${#recordings[@]}" -gt 0 ] || { notice "no samples were recorded for $name"; return 0; }
    # Sampling never fails the lane: a recording perf cannot read says why and is left out.
    local data
    for data in "${recordings[@]}"; do
        perf script -i "$data" -F comm,ip,sym,dso 2>> "$dir/perf.log" || notice "perf could not read $(basename "$data")"
    done | python3 "$here/oss-corpus/hotspots.py" fold --dso "$krusty_objects" > "$dir/$name.folded" ||
        { notice "could not fold the samples of $name: $(tail -n 3 "$dir/perf.log" | tr '\n' ' ')"; rm -f "$dir/$name.folded"; }
    rm -f "${recordings[@]}"
    [ ! -f "$dir/$name.folded" ] || notice "$(awk '{ n += $NF } END { print n + 0 }' "$dir/$name.folded") krusty samples in $name"
}

case ${1:-} in
    start) start "${2:?usage: ci-perf.sh start <dir>}" ;;
    stop) stop "${2:?usage: ci-perf.sh stop <dir> <name>}" "${3:?usage: ci-perf.sh stop <dir> <name>}" ;;
    *) sed -n '2,13p' "${BASH_SOURCE[0]}" >&2; exit 2 ;;
esac
