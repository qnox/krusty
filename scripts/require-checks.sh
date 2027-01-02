#!/usr/bin/env bash
# The last word of a job whose checks run on with continue-on-error: it fails unless every check
# succeeded, and prints each check's outcome.
#
#   RUN_CANCELLED=${{ job.status == 'cancelled' }} scripts/require-checks.sh "<name>=<outcome>"...
#
# When the run was cancelled, a check it cancelled or skipped is no failure of the job: the job ends
# cancelled, not red without a report. A check that failed still fails it, and so does one with no
# outcome at all. (Not `cancelled()`: GitHub allows status functions only in `if:`, and rejects the
# whole workflow otherwise; scripts/check-workflow-expressions.sh finds that.)
set -uo pipefail

status=0
for check in "$@"; do
  name="${check%=*}" outcome="${check##*=}"
  echo "$name: $outcome"
  case "$outcome" in
  success) ;;
  cancelled | skipped) [ "${RUN_CANCELLED:-false}" = true ] || status=1 ;;
  *) status=1 ;;
  esac
done
exit "$status"
