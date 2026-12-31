#!/usr/bin/env bash
# scripts/check-third-party-notices.py passes a listed file and a krusty-owned one, and fails an
# unlisted file that carries an outside copyright line, naming the file.
set -euo pipefail
# The fixtures' findings are not the job's: none of them goes into its reports.
unset KRUSTY_TEST_REPORTS
checker=$(cd "$(dirname "$0")" && pwd)/check-third-party-notices.py
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q .
printf '# Notices\n\n`src/listed.rs`\n`vendor/**`\n' > THIRD_PARTY_NOTICES.md
mkdir src vendor
printf '// Copyright (c) 2020 Someone Else\n' > src/listed.rs
printf '// Copyright (c) 2025 krusty contributors\n' > src/own.rs
printf '// Copyright (c) 2020 Someone Else\n' > vendor/a.rs
git add -A
python3 -I "$checker"
printf '// Third-party: translated from somewhere\n' > src/unlisted.rs
git add -A
if python3 -I "$checker" 2> err.txt; then
    echo "an unlisted outside file passed" >&2
    exit 1
fi
test "$(cat err.txt)" = "THIRD_PARTY_NOTICES.md does not list these files, which name an outside origin:
  src/unlisted.rs"
echo "check-third-party-notices ok"
