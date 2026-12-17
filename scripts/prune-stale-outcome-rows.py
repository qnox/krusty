#!/usr/bin/env python3
"""Remove the stale rows a failed CI log names from the outcome manifests.

A try goes red when a manifest lists a case that now passes (an expected failure that passes, or a
byte-identity row that is byte-identical). The fix is only ever a deletion, so it can be derived from
the log. This script reads a conformance job log (a file, or stdin) and deletes exactly those rows from
the manifest the log names. It never adds a row and never touches a failure the log reports in the
other direction ("expected pass, got fail", "expected byte-identical, got different bytes"): those are
regressions that need a fix, not a deletion.

  gh api repos/<owner>/<repo>/actions/jobs/<job id>/logs | scripts/prune-stale-outcome-rows.py
  scripts/prune-stale-outcome-rows.py job.log [--check]

`--check` only reports what would be removed. Run `scripts/check-outcome-lists.sh <base> HEAD` after.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STAMP = re.compile(r"^\d{4}-\d\d-\d\dT[\d:.]+Z ?")
MANIFEST = re.compile(r"(tests/box_(?:byte_non_identical|expected_failures)/[\w.\-]+/[\w.\-]+\.txt)")
BYTE_ROW = re.compile(r"^\s+(\S.*?): expected different bytes, got byte-identical; remove it from the list$")
OUTCOME_ROW = re.compile(r"^\s+(\S.*?): expected fail, got pass$")


def parse(lines):
    """The (manifest, row) deletions the log asks for."""
    rows = []
    current = None
    outcome = []
    for line in lines:
        line = STAMP.sub("", line.rstrip("\n"))
        if (m := OUTCOME_ROW.match(line)):
            outcome.append(m.group(1))
        elif "box conformance disagrees with" in line and (m := MANIFEST.search(line)):
            rows += [(m.group(1), r) for r in outcome]
            outcome = []
        elif "byte identity disagrees with" in line and (m := MANIFEST.search(line)):
            current = m.group(1)
        elif current and (m := BYTE_ROW.match(line)):
            rows.append((current, m.group(1)))
        elif current and not line.startswith(" "):
            current = None
    return rows


def main(argv):
    check = "--check" in argv
    args = [a for a in argv if a != "--check"]
    text = open(args[0], encoding="utf-8", errors="replace") if args else sys.stdin
    by_file = {}
    for manifest, row in parse(text):
        by_file.setdefault(manifest, set()).add(row)
    if not by_file:
        print("no stale rows named in the log")
        return 1
    for manifest, rows in sorted(by_file.items()):
        path = ROOT / manifest
        kept, removed = [], []
        for line in path.read_text().splitlines():
            (removed if line in rows else kept).append(line)
        missing = rows - set(removed)
        print(f"{manifest}: remove {len(removed)}" + (f", not listed: {sorted(missing)}" if missing else ""))
        if not check:
            path.write_text("\n".join(kept) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
