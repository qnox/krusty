#!/usr/bin/env bash
# Print how many test workers this host can run side by side: one per CPU, but no more than its
# memory holds at the given peak footprint per worker, and at least one.
#
# Usage: memory-workers.sh [--available] <MiB per worker> [MiB reserved for shared processes and host]
#        memory-workers.sh --total-mib     (the memory the workers share: MemTotal or the container's limit)
#
# `--available` budgets what the machine has free right now (MemAvailable, never more than the
# total above) instead of its total, for a host that other processes share: a sandbox whose
# 16 GiB several agents' builds and test runs draw on at once has far less than 16 GiB for the
# build that starts next. It is a snapshot taken when the script runs, so a caller asks again
# before each heavy stage.
#
# A worker's footprint is measured, not guessed: the product e2e suite peaked at 6.5 GB above an
# idle host with four test threads (about 1.6 GiB a thread: the test process's in-process compiles,
# its compiler-server JVMs, and a `krusty kotlinc-native` child per thread), so its callers pass
# 2048. Without a memory cap a 4-CPU host with 8 GB and no swap runs four and is OOM-killed (exit
# 137) while a 16 GB host with the same CPUs passes. The test process itself is a further 4.5 to
# 5.7 GiB resident (CI passes 5632 as the reservation), which leaves a 7.6 GiB host one worker.
#
# A memory limit (cgroup v2 `memory.max`, v1 `memory.limit_in_bytes`) replaces the host's
# `MemTotal` when it is lower, as the test harness budgets its own server JVMs: a 4 GiB container on
# a 16 GiB host is a 4 GiB machine, and the kernel kills at the limit. The limit is not only the
# one mounted at the root: a sandbox can put each command in a group of its own (13.7 GiB on a
# 16 GiB host), so the group this process is in and every group above it are read, and the lowest
# wins. `--available` also counts what such a group already holds, less the page cache it can drop.
#
# MEMORY_WORKERS_ROOT replaces / for /proc and /sys reads, so the tests can stand in a machine.
set -euo pipefail

available_only=0
if [ "${1:-}" = --available ]; then
  available_only=1
  shift
fi
total_only=0
if [ "${1:-}" = --total-mib ] && [ "$#" -eq 1 ]; then
  total_only=1
  set -- 1
fi
if [ "$#" -lt 1 ] || [ "$#" -gt 2 ] || ! [[ $1 =~ ^[1-9][0-9]*$ && ${2:-0} =~ ^(0|[1-9][0-9]*)$ ]]; then
  echo "usage: $0 <MiB per worker> [MiB reserved]" >&2
  exit 2
fi
per_worker_mib=$1
reserved_mib=${2:-0}
root=${MEMORY_WORKERS_ROOT:-}

cpus=$(grep -c '^processor' "$root/proc/cpuinfo" 2>/dev/null || true)
if [ -z "$root" ]; then
  # The scheduler's view (affinity and cgroup cpusets), as the test binaries' own default is.
  cpus=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo "${cpus:-1}")
fi
[ "${cpus:-0}" -ge 1 ] || cpus=1

mem_kib=$(awk '$1 == "MemTotal:" { print $2; exit }' "$root/proc/meminfo" 2>/dev/null || true)
if [ -z "$mem_kib" ]; then
  # No memory figure (not Linux): the CPU count alone, as before.
  echo "$cpus"
  exit 0
fi
mem_mib=$((mem_kib / 1024))

# The memory groups this process is in, as `<directory> <limit file> <usage file> <cache key>`, each
# followed by the groups above it.
memory_groups() {
  local controllers path directory
  {
    while IFS=: read -r _ controllers path; do
      case ",$controllers," in
        ,,) echo "$root/sys/fs/cgroup ${path:-/} memory.max memory.current inactive_file" ;;
        *,memory,*) echo "$root/sys/fs/cgroup/memory ${path:-/} memory.limit_in_bytes memory.usage_in_bytes total_inactive_file" ;;
      esac
    done <"$root/proc/self/cgroup"
  } 2>/dev/null || true
  # A container sees its own group mounted at the root, whatever path /proc names.
  echo "$root/sys/fs/cgroup / memory.max memory.current inactive_file"
  echo "$root/sys/fs/cgroup/memory / memory.limit_in_bytes memory.usage_in_bytes total_inactive_file"
}

# The lowest limit, and the least room left under any limit.
room_mib=
while read -r mount path limit_name usage_name cache_key; do
  path=${path%/}
  while :; do
    directory=$mount$path
    if [ -r "$directory/$limit_name" ]; then
      limit_bytes=$(tr -d '[:space:]' <"$directory/$limit_name")
      # `max` (no limit) is not a number; a v1 file without a limit holds a value near 2^63.
      if [[ $limit_bytes =~ ^[0-9]+$ ]] && ((limit_bytes / 1048576 < mem_kib / 1024)); then
        limit_mib=$((limit_bytes / 1048576))
        ((limit_mib >= mem_mib)) || mem_mib=$limit_mib
        used_bytes=0 cache_bytes=0
        [ ! -r "$directory/$usage_name" ] || used_bytes=$(tr -d '[:space:]' <"$directory/$usage_name")
        [ ! -r "$directory/memory.stat" ] ||
          cache_bytes=$(awk -v key="$cache_key" '$1 == key { print $2; exit }' "$directory/memory.stat")
        free_mib=$(((limit_bytes - used_bytes + ${cache_bytes:-0}) / 1048576))
        ((free_mib >= 0)) || free_mib=0
        if [ -z "$room_mib" ] || ((free_mib < room_mib)); then room_mib=$free_mib; fi
      fi
    fi
    [ -n "$path" ] || break
    path=${path%/*}
  done
done < <(memory_groups)

if [ "$available_only" = 1 ]; then
  avail_kib=$(awk '$1 == "MemAvailable:" { print $2; exit }' "$root/proc/meminfo" 2>/dev/null || true)
  if [ -n "$avail_kib" ]; then
    avail_mib=$((avail_kib / 1024))
    [ "$avail_mib" -ge "$mem_mib" ] || mem_mib=$avail_mib
  fi
  [ -z "$room_mib" ] || [ "$room_mib" -ge "$mem_mib" ] || mem_mib=$room_mib
fi
if [ "$total_only" = 1 ]; then
  echo "$mem_mib"
  exit 0
fi
by_memory=$(((mem_mib - reserved_mib) / per_worker_mib))
workers=$((cpus < by_memory ? cpus : by_memory))
[ "$workers" -ge 1 ] || workers=1
echo "$workers"
