#!/usr/bin/env bash
# drop-superseded-caches.sh <prefix> <current key>
#
# A generation-keyed cache is saved as `<prefix><run id>-<run attempt>`, and a restore takes the
# newest generation. Two writers save generations of one cache: the queue's delta merge
# (.github/workflows/kotlinc-cache.yml) and a master run of ci.yml. Each used to leave the other's
# generation behind, and the orphans counted against the repository's cache storage until GitHub
# evicted entries, including ones every run restores.
#
# Delete every generation of the cache on master that was created before the current one. A
# generation created after it is one the other writer published in the meantime: it holds
# recordings the current one lacks, and the next restore takes it. Nothing is deleted unless the
# current entry is listed: a save that did not land must not cost the entry it was meant to
# replace. An empty current key (nothing restored and nothing saved) is a no-op.
#
# Reads REPO (owner/name) and uses `gh` with the caller's token, which needs `actions: write`.
set -euo pipefail

prefix=$1
current=$2
[ -n "$current" ] || exit 0

ref=refs%2Fheads%2Fmaster
if ! listing=$(gh api --paginate "repos/$REPO/actions/caches?key=$prefix&ref=$ref&per_page=100" \
    --jq '.actions_caches[] | "\(.id) \(.created_at) \(.key)"'); then
    echo "drop-superseded-caches: could not list $prefix; nothing deleted" >&2
    exit 0
fi

# The listing matches by prefix, so it also holds any cache whose name merely starts the same way.
generation="^[0-9]+-[0-9]+\$"
current_created=
candidates=()
while read -r id created key; do
    [ -n "$id" ] || continue
    if [ "$key" = "$current" ]; then
        current_created=$created
    elif [[ $key == "$prefix"* && ${key#"$prefix"} =~ $generation ]]; then
        candidates+=("$id $created $key")
    fi
done <<<"$listing"

if [ -z "$current_created" ]; then
    echo "drop-superseded-caches: $current is not listed; nothing deleted" >&2
    exit 0
fi
# created_at is an ISO 8601 UTC timestamp, so it orders as text.
for entry in "${candidates[@]}"; do
    read -r id created key <<<"$entry"
    [[ $created < $current_created ]] || continue
    echo "drop-superseded-caches: deleting $key"
    gh api -X DELETE "repos/$REPO/actions/caches/$id" > /dev/null \
        || echo "drop-superseded-caches: could not delete $key" >&2
done
