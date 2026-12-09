#!/usr/bin/env bash
# Sample where a CI job's krusty code spends its CPU time.
#
#   ci-perf.sh start <dir>          begin a low-rate system-wide `perf record` into <dir>
#   ci-perf.sh stop <dir> <name>    stop it and write <dir>/<name>.folded
#
# The folded stacks keep only the samples with a frame in a krusty binary (the compiler, the e2e
# and the conformance test binaries), so the JVM, kotlinc and the build tools sampled beside them
# do not appear. Rendering the svg and the hotspot summary happens in the `flamegraphs` job, not
# in the lane. Sampling is best effort: a runner without `perf`, or one that does not let the job
# sample, says so and the job carries on unsampled, with no folded file.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# Frequency in Hz. The corpus job samples at 99; the lanes run for tens of minutes on every core.
frequency=${CI_PERF_FREQUENCY:-49}
krusty_objects='/(krusty|e2e-bin|conformance-bin)$'

notice() { echo "ci-perf: $*" >&2; }

start() {
    local dir=$1
    mkdir -p "$dir"
    rm -f "$dir/perf.pid" "$dir/perf.data"
    if ! command -v perf > /dev/null; then
        notice "perf is not installed on this runner; the job is not sampled"
        return 0
    fi
    local paranoid
    paranoid=$(cat /proc/sys/kernel/perf_event_paranoid 2> /dev/null || echo 3)
    if [ "$paranoid" -gt 0 ]; then
        sudo -n sysctl -w kernel.perf_event_paranoid=-1 kernel.kptr_restrict=0 > /dev/null 2>&1 || true
    fi
    perf record -a -g -F "$frequency" -o "$dir/perf.data" > "$dir/perf.log" 2>&1 &
    local pid=$!
    sleep 1
    if kill -0 "$pid" 2> /dev/null; then
        echo "$pid" > "$dir/perf.pid"
    else
        notice "perf cannot sample system-wide here ($(tail -n 1 "$dir/perf.log")); the job is not sampled"
    fi
}

stop() {
    local dir=$1 name=$2
    rm -f "$dir/$name.folded"
    [ -f "$dir/perf.pid" ] || return 0
    local pid
    pid=$(cat "$dir/perf.pid")
    kill -INT "$pid" 2> /dev/null || true
    # `start` ran in an earlier step, so perf is not this shell's child and `wait` cannot wait for
    # it: poll until it has written its header and exited.
    for _ in $(seq 1 300); do
        kill -0 "$pid" 2> /dev/null || break
        sleep 0.2
    done
    rm -f "$dir/perf.pid"
    # Sampling never fails the lane: a perf that cannot read its own recording says why and leaves
    # no folded file.
    if perf script -i "$dir/perf.data" -F comm,ip,sym,dso 2>> "$dir/perf.log" |
        python3 "$here/oss-corpus/hotspots.py" fold --dso "$krusty_objects" > "$dir/$name.folded"; then
        notice "$(awk '{ n += $NF } END { print n + 0 }' "$dir/$name.folded") krusty samples in $name"
    else
        notice "perf could not fold the samples of $name: $(tail -n 3 "$dir/perf.log" | tr '\n' ' ')"
        rm -f "$dir/$name.folded"
    fi
    rm -f "$dir/perf.data"
}

case ${1:-} in
    start) start "${2:?usage: ci-perf.sh start <dir>}" ;;
    stop) stop "${2:?usage: ci-perf.sh stop <dir> <name>}" "${3:?usage: ci-perf.sh stop <dir> <name>}" ;;
    *) sed -n '2,10p' "${BASH_SOURCE[0]}" >&2; exit 2 ;;
esac
