#!/usr/bin/env bash
# drop-superseded-caches.sh <prefix> <current key>
#
# A generation-keyed cache is saved as `<prefix><run id>-<run attempt>`, and a restore takes the
# newest generation. Two writers save generations of one cache: the queue's delta merge
# (.github/workflows/kotlinc-cache.yml) and a master run of ci.yml. Each used to leave the other's
# generation behind, and the orphans counted against the repository's cache storage until GitHub
# evicted entries, including ones every run restores.
#
# Delete every generation of the cache on master except the current one. Nothing is deleted
# unless the current entry is listed: a save that did not land must not cost the entry it was
# meant to replace. An empty current key (nothing restored and nothing saved) is a no-op.
#
# Reads REPO (owner/name) and uses `gh` with the caller's token, which needs `actions: write`.
set -euo pipefail

prefix=$1
current=$2
[ -n "$current" ] || exit 0

ref=refs%2Fheads%2Fmaster
if ! listing=$(gh api --paginate "repos/$REPO/actions/caches?key=$prefix&ref=$ref&per_page=100" \
    --jq '.actions_caches[] | "\(.id) \(.key)"'); then
    echo "drop-superseded-caches: could not list $prefix; nothing deleted" >&2
    exit 0
fi

# The listing matches by prefix, so it also holds any cache whose name merely starts the same way.
generation="^[0-9]+-[0-9]+\$"
superseded=()
found=0
while read -r id key; do
    [ -n "$id" ] || continue
    if [ "$key" = "$current" ]; then
        found=1
    elif [[ $key == "$prefix"* && ${key#"$prefix"} =~ $generation ]]; then
        superseded+=("$id $key")
    fi
done <<<"$listing"

if [ "$found" -ne 1 ]; then
    echo "drop-superseded-caches: $current is not listed; nothing deleted" >&2
    exit 0
fi
for entry in "${superseded[@]}"; do
    echo "drop-superseded-caches: deleting ${entry#* }"
    gh api -X DELETE "repos/$REPO/actions/caches/${entry%% *}" > /dev/null \
        || echo "drop-superseded-caches: could not delete ${entry#* }" >&2
done
