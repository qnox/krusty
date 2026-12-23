#!/usr/bin/env bash
# Print the highest supported stable Kotlin reference version in a manifest (default: kotlin-versions).
# The single definition behind `just max-version` and the just-free provisioning in run-tests.sh.
set -euo pipefail
manifest="${1:-$(dirname "$0")/../kotlin-versions}"
grep -vE '^\s*(#|$)' "$manifest" | awk '{print $1}' | bash "$(dirname "$0")/sort-kotlin-versions.sh" | awk '!/-/ { stable = $0 } END { print stable }'
