#!/usr/bin/env bash
# GitHub refuses a whole workflow, before any job starts and with no log, when a status function
# (success(), failure(), cancelled(), always()) is used outside an `if:`: the run fails in seconds
# with no jobs. This finds each such `${{ }}` in .github/workflows, as scripts/smoke.sh and the lint
# job run it.
#
#   scripts/check-workflow-expressions.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
here="$root/scripts"
cd "$root"
status=0
said=$(python3 -I - .github/workflows/*.yml 2>&1 <<'PY'
import re, sys
STATUS = re.compile(r"\b(success|failure|cancelled|always)\s*\(\s*\)")
KEY = re.compile(r"^(\s*)(- )?([A-Za-z0-9_-]+):\s*(.*)$")
bad = []
for path in sys.argv[1:]:
    within = None  # the indent of the `if:` whose folded value this line continues
    for n, line in enumerate(open(path), 1):
        indent = len(line) - len(line.lstrip(" "))
        if within is not None and (not line.strip() or indent > within):
            continue
        within = None
        key = KEY.match(line)
        if key and key.group(3) == "if":
            if key.group(4).strip()[:1] in (">", "|"):
                within = len(key.group(1)) + len(key.group(2) or "")
            continue
        for expr in re.findall(r"\$\{\{(.*?)\}\}", line):
            if STATUS.search(expr):
                bad.append(f"{path}:{n}: {line.strip()}")
if bad:
    print("\n".join(bad))
    print("a status function (success(), failure(), cancelled(), always()) is allowed only in `if:`; GitHub rejects the workflow before any job starts", file=sys.stderr)
    sys.exit(1)
PY
) || status=$?
[ -z "$said" ] || printf '%s\n' "$said" >&2
if [ "$status" -ne 0 ]; then
  while IFS= read -r finding; do
    [[ $finding =~ ^([^:]+):([0-9]+):[[:space:]]*(.*)$ ]] || continue
    bash "$here/report-sarif.sh" workflow-expressions "a status function outside if:, so GitHub rejects the workflow: ${BASH_REMATCH[3]}" "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}" || true
  done <<<"$said"
fi
exit "$status"
