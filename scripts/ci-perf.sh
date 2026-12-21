#!/usr/bin/env bash
# Sample where a CI job's krusty code spends its CPU time.
#
#   ci-perf.sh start <dir>          check that perf can sample here and enable sampling for the job
#   ci-perf.sh stop <dir> <name>    fold the samples taken since into <dir>/<name>.folded
#
# With sampling enabled (KRUSTY_CI_PERF_DIR in the job's environment), `run_with_deadline`
# (test-deadline.sh), which runs every test binary of a lane, wraps its command in
# `perf record -e cpu-clock:u` at a low rate. That samples the command and every process it
# spawns, in user space, which `start` makes possible by lifting `perf_event_paranoid` when the runner restricts it.
# The folded stacks keep only the samples with a frame in a krusty binary (the compiler, the e2e and
# the conformance test binaries), so the JVM and kotlinc started beside them do not appear. The
# svg and hotspot summary are drawn by the `flamegraphs` job, not in the lane. Sampling is best
# effort: a runner without a working `perf` says so and the job carries on unsampled.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
krusty_objects='/(krusty|e2e-bin|conformance-bin)$'

notice() { echo "ci-perf: $*" >&2; }

# The command line the job's wrapper uses (test-deadline.sh), so the probe fails where the real
# recording would.
probe() {
    perf record -q -e cpu-clock:u -F "${KRUSTY_CI_PERF_FREQUENCY:-49}" -g -o "$1/probe.data" -- true > "$1/perf.log" 2>&1
}

# Hosted runners restrict unprivileged sampling (`kernel.perf_event_paranoid`, which Ubuntu raises
# to 4) but give the job passwordless sudo, so lift the restriction when the probe is refused.
allow_sampling() {
    sudo -n sysctl -w kernel.perf_event_paranoid=-1 >> "$1/perf.log" 2>&1 || return 1
    # Kernel addresses are not needed for the user-space samples; a refusal here is not fatal.
    sudo -n sysctl -w kernel.kptr_restrict=0 >> "$1/perf.log" 2>&1 || true
}

start() {
    local dir=$1
    mkdir -p "$dir"
    rm -f "$dir"/*.data "$dir/perf.log"
    if ! command -v perf > /dev/null; then
        notice "perf is not installed on this runner; the job is not sampled"
        return 0
    fi
    if ! probe "$dir"; then
        local refusal
        refusal=$(tail -n 1 "$dir/perf.log")
        if allow_sampling "$dir" && probe "$dir"; then
            notice "perf was restricted ($refusal); lifted it with sysctl"
        else
            notice "perf cannot sample here ($(tail -n 1 "$dir/perf.log")); the job is not sampled"
            rm -f "$dir/probe.data"
            return 0
        fi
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
    # Every test command writes its own recording, so a lane has hundreds of them. `--no-inline`
    # skips the addr2line walk for inlined frames, which dominates the cost of `perf script` on a
    # large binary, and the recordings are converted in parallel, one output file each.
    printf '%s\0' "${recordings[@]}" |
        xargs -0 -P "$(nproc)" -I{} sh -c \
            'perf script -i "$1" --no-inline -F comm,ip,sym,dso > "$1.script" 2>> "$2" || echo "ci-perf: perf could not read $(basename "$1")" >&2' \
            _ {} "$dir/perf.log"
    local -a scripts=("${recordings[@]/%/.script}")
    cat "${scripts[@]}" | python3 "$here/oss-corpus/hotspots.py" fold --dso "$krusty_objects" > "$dir/$name.folded" ||
        { notice "could not fold the samples of $name: $(tail -n 3 "$dir/perf.log" | tr '\n' ' ')"; rm -f "$dir/$name.folded"; }
    rm -f "${scripts[@]}"
    rm -f "${recordings[@]}"
    [ ! -f "$dir/$name.folded" ] || notice "$(awk '{ n += $NF } END { print n + 0 }' "$dir/$name.folded") krusty samples in $name"
}

case ${1:-} in
    start) start "${2:?usage: ci-perf.sh start <dir>}" ;;
    stop) stop "${2:?usage: ci-perf.sh stop <dir> <name>}" "${3:?usage: ci-perf.sh stop <dir> <name>}" ;;
    *) sed -n '2,13p' "${BASH_SOURCE[0]}" >&2; exit 2 ;;
esac
