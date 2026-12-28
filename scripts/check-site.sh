#!/usr/bin/env bash
# The site is built from files outside site/ (the README's support tables, the quirk table, the
# compatibility document), and only the pages workflow on master publishes it. Building it and
# running its tests here rejects a change the page cannot follow before it lands, instead of
# failing the next deploy. Run by the lint job and by scripts/smoke.sh.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
command -v npm >/dev/null || { echo "check-site: npm is required (CI uses Node 22)" >&2; exit 1; }
cd "$root/site"
npm ci --no-audit --no-fund
npm run build
npm test
