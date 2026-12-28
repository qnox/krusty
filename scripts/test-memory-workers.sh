#!/usr/bin/env bash
# Exercise scripts/memory-workers.sh against stand-in /proc trees: the worker count is the CPU
# count capped by memory at the given per-worker footprint, and never below one.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT

# machine <name> <cpus> <MemTotal kB or -> creates a stand-in /proc under the fixture.
machine() {
    local root=$fixture/$1 i
    mkdir -p "$root/proc"
    : > "$root/proc/cpuinfo"
    for ((i = 0; i < $2; i++)); do
        printf 'processor\t: %d\nmodel name\t: Stand-in CPU\n\n' "$i" >> "$root/proc/cpuinfo"
    done
    if [[ $3 == - ]]; then
        rm -f "$root/proc/meminfo"
    else
        printf 'MemTotal:       %s kB\nMemFree:         1048576 kB\n' "$3" > "$root/proc/meminfo"
    fi
}

failures=0
expect() {
    local name=$1 per_worker=$2 expected=$3 actual
    shift 3
    actual=$(MEMORY_WORKERS_ROOT=$fixture/$name bash "$repo/scripts/memory-workers.sh" "$per_worker" "$@")
    if [[ $actual != "$expected" ]]; then
        echo "FAIL $name ($per_worker MiB a worker): expected $expected, got $actual" >&2
        failures=$((failures + 1))
    fi
}

# The self-hosted 4-CPU runner reports 7.6 GiB; GitHub's 4-CPU runner 15.6 GiB.
machine small 4 7969177
machine github 4 16357892
machine tiny 4 1048576
machine wide 32 16357892
machine unknown 6 -
# A container limit lower than the host's memory is the machine's memory; `max` and a limit above
# the host's change nothing.
machine capped 4 16357892
machine uncapped 4 16357892
machine v1capped 4 16357892
machine v1nolimit 4 16357892
mkdir -p "$fixture/capped/sys/fs/cgroup" "$fixture/uncapped/sys/fs/cgroup" \
    "$fixture/v1capped/sys/fs/cgroup/memory" "$fixture/v1nolimit/sys/fs/cgroup/memory"
echo 4294967296 > "$fixture/capped/sys/fs/cgroup/memory.max"
echo max > "$fixture/uncapped/sys/fs/cgroup/memory.max"
echo 4294967296 > "$fixture/v1capped/sys/fs/cgroup/memory/memory.limit_in_bytes"
echo 9223372036854771712 > "$fixture/v1nolimit/sys/fs/cgroup/memory/memory.limit_in_bytes"

expect small 2048 3
expect github 2048 4
expect tiny 2048 1
expect wide 2048 7
expect unknown 2048 6
expect capped 2048 2
expect uncapped 2048 4
expect v1capped 2048 2
expect v1nolimit 2048 4

# The e2e binary is 4.5 to 5.7 GiB resident, so CI reserves 5632 MiB for it: the 7.6 GiB runner
# (which was OOM-killed with two workers at a 3072 reservation) gets one.
expect small 2048 1 5632
expect github 2048 4 5632
expect tiny 2048 1 5632
expect wide 2048 5 5632
expect unknown 2048 6 5632

# --available budgets the free memory, never more than the total: 16 GiB with 9.7 GiB free at 2048
# MiB a worker and 2048 reserved is three, and a 4 GiB container with more than that free is two.
machine busy 4 16357892
printf 'MemTotal:       16357892 kB\nMemAvailable:    9961472 kB\n' > "$fixture/busy/proc/meminfo"
machine idle 4 16357892
printf 'MemTotal:       16357892 kB\nMemAvailable:   15990000 kB\n' > "$fixture/idle/proc/meminfo"
mkdir -p "$fixture/idle/sys/fs/cgroup"
echo 4294967296 > "$fixture/idle/sys/fs/cgroup/memory.max"
machine nofigure 4 16357892
actual=$(MEMORY_WORKERS_ROOT=$fixture/busy bash "$repo/scripts/memory-workers.sh" --available 2048 2048)
[[ $actual == 3 ]] || { echo "FAIL --available on a busy host: expected 3, got $actual" >&2; failures=$((failures + 1)); }
actual=$(MEMORY_WORKERS_ROOT=$fixture/busy bash "$repo/scripts/memory-workers.sh" 2048 2048)
[[ $actual == 4 ]] || { echo "FAIL the total on a busy host is unchanged: expected 4, got $actual" >&2; failures=$((failures + 1)); }
actual=$(MEMORY_WORKERS_ROOT=$fixture/idle bash "$repo/scripts/memory-workers.sh" --available 2048)
[[ $actual == 2 ]] || { echo "FAIL --available under a container limit: expected 2, got $actual" >&2; failures=$((failures + 1)); }
actual=$(MEMORY_WORKERS_ROOT=$fixture/nofigure bash "$repo/scripts/memory-workers.sh" --available 2048)
[[ $actual == 4 ]] || { echo "FAIL --available without a MemAvailable figure falls back to the total: expected 4, got $actual" >&2; failures=$((failures + 1)); }
actual=$(MEMORY_WORKERS_ROOT=$fixture/busy bash "$repo/scripts/memory-workers.sh" --available --total-mib)
[[ $actual == 9728 ]] || { echo "FAIL --available --total-mib: expected 9728, got $actual" >&2; failures=$((failures + 1)); }

# The limit of the group the process runs in, not only the root's: a v1 sandbox caps each command
# below an unlimited root (13674 MiB here, 2048 of it in use and 1024 of that droppable cache), and
# a v2 limit can sit on a group above the process's own.
machine nested1 4 16357892
printf 'MemTotal:       16357892 kB\nMemAvailable:   15990000 kB\n' > "$fixture/nested1/proc/meminfo"
group=$fixture/nested1/sys/fs/cgroup/memory/api/session/shell
mkdir -p "$group" "$fixture/nested1/proc/self"
printf '5:devices:/\n4:memory:/api/session/shell\n0::/\n' > "$fixture/nested1/proc/self/cgroup"
echo 9223372036854771712 > "$fixture/nested1/sys/fs/cgroup/memory/memory.limit_in_bytes"
echo 14338285568 > "$group/memory.limit_in_bytes"
echo 2147483648 > "$group/memory.usage_in_bytes"
echo 'total_inactive_file 1073741824' > "$group/memory.stat"
machine nested2 4 16357892
mkdir -p "$fixture/nested2/sys/fs/cgroup/outer/inner" "$fixture/nested2/proc/self"
printf '0::/outer/inner\n' > "$fixture/nested2/proc/self/cgroup"
echo max > "$fixture/nested2/sys/fs/cgroup/outer/inner/memory.max"
echo 4294967296 > "$fixture/nested2/sys/fs/cgroup/outer/memory.max"
for case in "nested1 13674" "nested2 4096"; do
    read -r name expected <<<"$case"
    actual=$(MEMORY_WORKERS_ROOT=$fixture/$name bash "$repo/scripts/memory-workers.sh" --total-mib)
    [[ $actual == "$expected" ]] || { echo "FAIL $name --total-mib: expected $expected, got $actual" >&2; failures=$((failures + 1)); }
done
actual=$(MEMORY_WORKERS_ROOT=$fixture/nested1 bash "$repo/scripts/memory-workers.sh" --available --total-mib)
[[ $actual == 12650 ]] || { echo "FAIL --available in a capped group: expected 12650, got $actual" >&2; failures=$((failures + 1)); }

total=$(MEMORY_WORKERS_ROOT=$fixture/capped bash "$repo/scripts/memory-workers.sh" --total-mib)
if [[ $total != 4096 ]]; then
    echo "FAIL --total-mib of a 4 GiB container: expected 4096, got $total" >&2
    failures=$((failures + 1))
fi

for bad in "" 0 -1 two; do
    if MEMORY_WORKERS_ROOT=$fixture/small bash "$repo/scripts/memory-workers.sh" $bad >/dev/null 2>&1; then
        echo "FAIL a per-worker footprint of '$bad' is refused" >&2
        failures=$((failures + 1))
    fi
done

if [[ $failures -ne 0 ]]; then
    exit 1
fi
echo "memory-workers: all cases pass"
