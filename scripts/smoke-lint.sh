# Sourced by scripts/smoke.sh: lint checks run as background jobs beside the build. Tested by
# scripts/test-smoke-lint.sh.
#
# The caller sets `merge_dir` (where each job runs) and `lint_logs`, and defines `step`.
lint_names=()
lint_pids=()

# lint_job <name> <command...>: one lint check in the merge worktree, in the background. It reports
# its result as soon as it ends, so a run that dies in a later step has already said what passed.
lint_job() {
  local name=$1
  shift
  lint_names+=("$name")
  (
    if (cd "$merge_dir" && "$@") >"$lint_logs/${name// /_}.log" 2>&1; then
      step "ok: $name"
    else
      step "FAILED: $name"
      exit 1
    fi
  ) &
  lint_pids+=($!)
}

# Waits for the lint jobs and prints the log of each that failed; fails if any did.
finish_lint() {
  local i failed_lint=0
  for i in "${!lint_names[@]}"; do
    wait "${lint_pids[$i]}" && continue
    echo "smoke: log of ${lint_names[$i]}:" >&2
    tail -n 80 "$lint_logs/${lint_names[$i]// /_}.log" >&2
    failed_lint=1
  done
  lint_names=()
  lint_pids=()
  [ "$failed_lint" = 0 ] || { echo "smoke: lint checks failed" >&2; exit 1; }
}
