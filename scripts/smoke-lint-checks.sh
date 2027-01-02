# The lint checks of scripts/smoke.sh. It sources this file from the merge of the branch with
# origin/master and runs each check there, so the list and the scripts it names come from one tree.
# `lint_job <name> <command...>` and `affected <path>...` are smoke.sh's.
lint_job "rustfmt" just fmt-check
lint_job "legacy baseline" just legacy-baseline-check
lint_job "workflow pins" scripts/check-workflow-pins.sh
lint_job "workflow expressions" scripts/check-workflow-expressions.sh
lint_job "cache writers" scripts/check-cache-writers.sh
lint_job "gradle wrappers" scripts/check-gradle-wrappers.sh origin/master
lint_job "pinned IntelliJ patch" scripts/check-intellij-patch.sh
# The site is built from files outside site/; CI rejects a change the page cannot follow.
lint_job "the site builds and its tests pass" scripts/check-site.sh
# The scripts' own tests, which `just lint` depends on. A merge that changes none of them runs the
# very scripts and recipes master's own run already checked.
if [ -n "$(affected 'scripts/*' 'justfile' '.github/*')" ]; then
  lint_job "script self-tests" just lint-tests
fi
