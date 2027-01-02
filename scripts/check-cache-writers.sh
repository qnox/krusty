#!/usr/bin/env bash
# Every workflow step that can write to the repository's GitHub Actions cache must be listed in
# scripts/cache-writers.txt, and every listed entry must still exist.
#
# The repository cache is 10 GB and GitHub evicts the least recently used entries when it is full,
# whatever their owner or their value. One writer that saves a few GB per run therefore costs
# everything the other jobs restore: a nightly job saving sixteen 0.3 to 2.8 GB entries evicted the
# kotlinc reference caches, and every Wasm and Native conformance job then rebuilt them cold.
# A new writer needs a line in the list, which puts its size and its ref restriction in review.
#
#   scripts/check-cache-writers.sh [workflow-dir [list-file]]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
here="$root/scripts"
sarif() { bash "$here/report-sarif.sh" "$@" || true; }
dir="${1:-$root/.github/workflows}"
list="${2:-$root/scripts/cache-writers.txt}"

status=0
said=$(python3 -I - "$dir" "$list" 2>&1 <<'PY'
import glob, os, re, sys

directory, listing = sys.argv[1:3]
WRITER = re.compile(r"uses:\s*(actions/cache/save|actions/cache|Swatinem/rust-cache)@")
INDENT = lambda line: len(line) - len(line.lstrip())


def writers(path):
    lines = open(path).read().split("\n")
    found = []
    for i, line in enumerate(lines):
        kind = WRITER.search(line)
        if not kind:
            continue
        start = i
        while start > 0 and not (re.match(r"\s*- ", lines[start]) and INDENT(lines[start]) <= INDENT(line)):
            start -= 1
        step = INDENT(lines[start])
        end = i + 1
        while end < len(lines):
            text = lines[end]
            if text.strip() and (INDENT(text) < step or (INDENT(text) == step and text.lstrip().startswith("- "))):
                break
            end += 1
        job = "(top)"
        for j in range(start, -1, -1):
            match = re.fullmatch(r"  ([A-Za-z0-9_-]+):\s*", lines[j])
            if match:
                job = match.group(1)
                break
        named = re.search(r"^\s*(?:- )?name:\s*(.+?)\s*$", "\n".join(lines[start:end]), re.M)
        found.append((os.path.basename(path), job, kind.group(1), named.group(1) if named else "-"))
    return found


actual = sorted({w for path in glob.glob(os.path.join(directory, "*.yml")) for w in writers(path)})
agreed = set()
for number, line in enumerate(open(listing), 1):
    entry = line.split("#", 1)[0].strip()
    if entry:
        parts = tuple(part.strip() for part in entry.split("|"))
        if len(parts) != 4:
            sys.exit(f"{listing}:{number}: expected 'workflow | job | action | step name'")
        agreed.add(parts)

unlisted = [w for w in actual if w not in agreed]
stale = sorted(agreed - set(actual))
for w in unlisted:
    print("unlisted cache writer: " + " | ".join(w), file=sys.stderr)
for w in stale:
    print("listed cache writer no longer exists: " + " | ".join(w), file=sys.stderr)
if unlisted or stale:
    print(f"add or remove the line in {os.path.relpath(listing)}, stating the size of what it saves "
          "and the refs that may save it", file=sys.stderr)
    sys.exit(1)
PY
) || status=$?
[ -z "$said" ] || printf '%s\n' "$said" >&2
if [ "$status" -ne 0 ]; then
  while IFS= read -r finding; do
    case "$finding" in "unlisted cache writer: "* | "listed cache writer no longer exists: "*)
      sarif cache-writers "$finding" "${list#"$root"/}" ;;
    esac
  done <<<"$said"
fi
exit "$status"
