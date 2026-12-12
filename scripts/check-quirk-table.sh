#!/usr/bin/env bash
# The site's compatibility page reads the quirk table when it is built, and only the pages workflow
# on master builds the site. Reading the table here rejects an entry the page cannot read before it
# lands, instead of failing the next deploy. Run by the lint job and by scripts/smoke.sh.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
command -v node >/dev/null || { echo "check-quirk-table: node is required (CI uses Node 22)" >&2; exit 1; }
cd "$root/site"
node -e 'import("./scripts/quirks.mjs").then((m) => console.log(`${m.readQuirks().quirks.length} quirks`))'
