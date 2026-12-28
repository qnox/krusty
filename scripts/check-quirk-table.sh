#!/usr/bin/env bash
# Stands in for a check that scripts/check-site.sh replaced. A branch whose scripts/smoke.sh predates
# that runs its own lint list on the merge with origin/master, and so still calls this name. Delete
# once no open branch does: `git grep check-quirk-table.sh <branch> -- scripts/smoke.sh`.
exec "$(dirname "${BASH_SOURCE[0]}")/check-site.sh"
