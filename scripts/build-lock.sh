# Sourced by scripts/smoke.sh: `with_build_lock <command...>` runs a heavy cargo build while holding
# a machine-wide advisory lock, so builds of concurrent smoke runs take turns instead of sharing the
# memory (two krusty builds at once exhaust a 16 GiB sandbox and the kernel kills one).
#
# The lock is a kernel `flock` on an open file descriptor of a lock file outside every worktree and
# target directory (KRUSTY_BUILD_LOCK, default ${XDG_RUNTIME_DIR:-/tmp}/krusty-build.lock). The kernel
# drops it when the last process holding the descriptor exits, so a killed smoke run, or a killed
# build, leaves nothing stale; the lock file itself is only a name and is never removed. It is held
# around the command alone, never across a whole run, so the conformance lanes of one run are not
# queued behind another run's build. A command runs in a subshell: the descriptor closes with it.
#
# KRUSTY_SMOKE_NO_BUILD_LOCK=1 skips the lock. Without `flock` (util-linux; absent on macOS) the
# command runs unlocked after a note.
build_lock_file="${KRUSTY_BUILD_LOCK:-${XDG_RUNTIME_DIR:-/tmp}/krusty-build.lock}"

with_build_lock() { # <command...>
  if [ "${KRUSTY_SMOKE_NO_BUILD_LOCK:-}" = 1 ]; then
    "$@"
    return
  fi
  if ! command -v flock >/dev/null 2>&1; then
    echo "smoke: flock is not installed; building without the machine-wide build lock" >&2
    "$@"
    return
  fi
  (
    exec 9>>"$build_lock_file" || {
      echo "smoke: cannot open $build_lock_file; building without the machine-wide build lock" >&2
      exec 9>&-
    }
    if { true >&9; } 2>/dev/null && ! flock -n 9; then
      local began=$SECONDS holder
      holder="$(cat "$build_lock_file" 2>/dev/null || true)"
      echo "smoke: waiting for another build${holder:+ ($holder)} ..." >&2
      flock 9
      echo "smoke: waited $((SECONDS - began))s for the other build" >&2
    fi
    # Who holds it, for the next waiter's message (the file's content is informational only).
    printf 'pid %s since %s\n' "$$" "$(date +%H:%M:%S)" >"$build_lock_file" 2>/dev/null || true
    "$@"
  )
}
