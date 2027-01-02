#!/usr/bin/env python3
"""Fail when a tracked file names an outside origin and THIRD_PARTY_NOTICES.md does not list it.

A file names an outside origin when it carries a `Third-party:` marker, an SPDX license identifier,
or a copyright line whose holder is not the krusty maintainers. The notices file lists a path
literally, as a directory prefix ending in `/`, a `**` glob under a prefix, or with one
`{a,b}` group that expands to several names.
"""
import os
import re
import subprocess
import sys

NOTICES = "THIRD_PARTY_NOTICES.md"


def report(message, path):
    """One SARIF result per finding when reports are asked for (scripts/report-sarif.sh); never fails."""
    if os.environ.get("KRUSTY_TEST_REPORTS"):
        writer = os.path.join(os.path.dirname(os.path.abspath(__file__)), "report-sarif.sh")
        try:
            subprocess.run(["bash", writer, "third-party-notices", message, path], check=False)
        except OSError:
            pass
SCANNED = (".rs", ".c", ".h", ".kt", ".java", ".kts", ".py", ".sh", ".js", ".mjs", ".ts")
OWN = re.compile(r"krusty|Efimchuk|qnox", re.I)
MARKER = re.compile(r"Third-party:|SPDX-License-Identifier|Copyright\s*(\(c\)|\(C\)|©)", re.I)
SKIP = (NOTICES, "scripts/check-third-party-notices.py", "scripts/test-check-third-party-notices.sh")


def expand(path):
    match = re.search(r"\{([^{}]*)\}", path)
    if not match:
        return [path]
    return [p for part in match.group(1).split(",")
            for p in expand(path[:match.start()] + part + path[match.end():])]


def listed_paths(text):
    paths = set()
    for token in re.findall(r"`([^`\s]+)`", text):
        if "/" in token or token.endswith(SCANNED):
            paths.update(expand(token))
    return paths


def is_listed(path, listed):
    for entry in listed:
        if entry == path:
            return True
        if entry.endswith("**") and path.startswith(entry[:-2]):
            return True
        if entry.endswith("/") and path.startswith(entry):
            return True
    return False


def outside(text):
    for line in text.splitlines():
        if not MARKER.search(line):
            continue
        if "Third-party:" in line or "SPDX" in line:
            return True
        if not OWN.search(line):
            return True
    return False


def main():
    files = subprocess.check_output(["git", "ls-files", "-z"], text=True).split("\0")
    listed = listed_paths(open(NOTICES, encoding="utf-8").read())
    missing = []
    for path in files:
        if not path or path in SKIP or not path.endswith(SCANNED):
            continue
        if path.startswith(("tests/", "site/")):
            continue
        try:
            text = open(path, encoding="utf-8", errors="ignore").read()
        except OSError:
            continue
        if outside(text) and not is_listed(path, listed):
            missing.append(path)
    if missing:
        print(f"{NOTICES} does not list these files, which name an outside origin:", file=sys.stderr)
        for path in missing:
            print(f"  {path}", file=sys.stderr)
            report(f"{NOTICES} does not list {path}, which names an outside origin", path)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
