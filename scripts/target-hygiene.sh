#!/usr/bin/env bash
# Target-directory hygiene for the harness. Sourced by run-tests.sh before the first cargo build.
#
# Cargo never garbage-collects `target/` on stable: every distinct (crate, features, profile, deps)
# hash keeps its artifacts and incremental cache forever, and a rustc that is killed mid-codegen
# (timeout, OOM, Ctrl-C, agent deadline) leaves its per-codegen-unit `*.rcgu.o` temporaries in
# `deps/`. One worktree accumulated 26 GB of such objects in a week. Two guards:
#
# * `gate` is a Cargo *profile* (`--profile gate`), never a target dir. `--target-dir target/gate`
#   or `CARGO_TARGET_DIR=target/gate` builds the *dev* profile into `target/gate/debug`, where
#   nothing reuses or cleans it. Reject that shape, and remove nested profile dirs when found.
# * Prune orphan `*.rcgu.o` older than a cutoff. rustc deletes its object temporaries itself after
#   a successful link, so any that survive past the cutoff belong to a build that died. Fresh ones
#   may still be owned by a live rustc (a sibling shell in the same worktree) and are left alone.
# * Prune old incremental sessions. Every changed incremental build writes a new session (hundreds of
#   MB for krusty) to `<profile>/incremental/<crate>-<hash>/s-<stamp>-<id>-<svh>`; rustc only drops
#   the ones it knows are stale at the end of its own compile, so sessions orphaned by killed builds
#   and finalized ones no later build references pile up (one shared target reached 26 GiB). Per
#   crate dir keep the newest finalized session and any younger than KRUSTY_TARGET_PRUNE_SESSION_HOURS
#   (default 24); never touch a `-working` session or one whose `.lock` is held (rustc flocks
#   `s-<stamp>-<id>.lock`, exclusively while writing, shared while reading it as a base).
#   KRUSTY_TARGET_PRUNE_DRY_RUN=1 reports without deleting.

target_hygiene_reject_profile_dir() {
  local root="${1%/}"
  case "$(basename "$root")" in
    gate|gate-*)
      echo "run-tests.sh: refusing CARGO_TARGET_DIR/--target-dir '$1'." >&2
      echo "  'gate' is a Cargo profile, not a target directory: build with '--profile gate'" >&2
      echo "  (run-tests.sh already does). A profile-named target dir nests a dev-profile build" >&2
      echo "  under '$1/debug' that nothing reuses or cleans." >&2
      return 2
      ;;
  esac
}

# target_hygiene_prune <target_root> [max_age_minutes]
target_hygiene_prune() {
  local root="${1%/}" max_age="${2:-360}" profile nested pruned=0 n
  [ -d "$root" ] || return 0
  for nested in "$root"/gate/debug "$root"/gate/release "$root"/gate-*/debug; do
    [ -d "$nested" ] || continue
    echo "run-tests.sh: removing $nested ($(du -sh "$nested" 2>/dev/null | cut -f1)): a nested dev-profile build left by '--target-dir ${nested%/*}'; use '--profile gate'." >&2
    rm -rf "$nested"
  done
  for profile in "$root"/*/deps; do
    [ -d "$profile" ] || continue
    n=$(find "$profile" -maxdepth 1 -name '*.rcgu.o' -type f -mmin "+$max_age" -print -delete 2>/dev/null | wc -l | tr -d ' ' || true)
    pruned=$((pruned + n))
  done
  [ "$pruned" -gt 0 ] && echo "run-tests.sh: pruned $pruned orphan codegen object(s) (*.rcgu.o older than ${max_age}m) under $root" >&2
  target_hygiene_prune_incremental "$root"
  return 0
}

# target_hygiene_prune_incremental <target_root>
# Sessions are only ever deleted from `<root>/<profile>/incremental/<crate>-<hash>/`; symlinks, and
# anything that resolves outside <root>, are left alone. When unsure a session is idle, keep it.
target_hygiene_prune_incremental() {
  local root="${1%/}" hours="${KRUSTY_TARGET_PRUNE_SESSION_HOURS:-24}" dry="${KRUSTY_TARGET_PRUNE_DRY_RUN:-0}"
  local real inc crate session lock now cutoff newest mtime bytes freed=0 count=0 verb=removed
  [ -d "$root" ] && [ ! -L "$root" ] || return 0
  case "$hours" in '' | *[!0-9]*) hours=24 ;; esac
  real=$(cd "$root" && pwd -P) || return 0
  [ "$dry" = 1 ] && verb="would remove"
  now=$(date +%s)
  cutoff=$((now - hours * 3600))
  for inc in "$real"/*/incremental; do
    [ -d "$inc" ] && [ ! -L "$inc" ] && [ ! -L "${inc%/incremental}" ] || continue
    for crate in "$inc"/*/; do
      crate="${crate%/}"
      [ -d "$crate" ] && [ ! -L "$crate" ] || continue
      newest=""
      # Newest first: the first finalized session is the one the next build starts from.
      while IFS= read -r session; do
        [ -d "$session" ] && [ ! -L "$session" ] || continue
        case "$session" in *-working) continue ;; esac
        if [ -z "$newest" ]; then
          newest=$session
          continue
        fi
        mtime=$(stat -c %Y "$session" 2>/dev/null) || continue
        [ "$mtime" -lt "$cutoff" ] || continue
        # `s-<stamp>-<id>-<svh>` is locked through `s-<stamp>-<id>.lock`. A held lock (shared or
        # exclusive) means a build is reading or writing it: a failed non-blocking probe keeps it.
        lock="${session%-*}.lock"
        if [ -e "$lock" ]; then
          [ -f "$lock" ] && [ ! -L "$lock" ] || continue
          exec 9<"$lock" || continue
          flock -n -x 9 || { exec 9<&-; continue; }
        fi
        bytes=$(du -sb "$session" 2>/dev/null | cut -f1)
        [ "$dry" = 1 ] || rm -rf -- "$session" "$lock"
        exec 9<&-
        echo "run-tests.sh: $verb ${session#"$real"/} (${bytes:-0} bytes)" >&2
        freed=$((freed + ${bytes:-0}))
        count=$((count + 1))
      done < <(find "$crate" -mindepth 1 -maxdepth 1 -name 's-*' -type d -printf '%T@ %p\n' 2>/dev/null | sort -rn | cut -d' ' -f2-)
    done
  done
  [ "$count" -gt 0 ] && echo "run-tests.sh: $verb $count incremental session(s) older than ${hours}h under $real: $freed bytes" >&2
  return 0
}
