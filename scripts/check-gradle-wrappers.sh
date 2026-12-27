#!/usr/bin/env bash
# Check every committed gradle-wrapper.jar against the checksum Gradle publishes for the version its
# gradle-wrapper.properties names, and require that properties file to pin the distribution's own
# SHA-256 to the published one.
#
#   scripts/check-gradle-wrappers.sh [base-rev]
#
# The published checksums are pinned in scripts/gradle-wrapper.sha256. A row already in that file at
# base-rev was checked against services.gradle.org by the change that added it, so only rows new
# since base-rev are downloaded and compared. Without a base-rev, or when it is HEAD itself, every
# row is.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

pins=scripts/gradle-wrapper.sha256
base=${1:-}
trusted=
if [[ -n $base ]]; then
  if ! base_commit=$(git rev-parse --verify --quiet "$base^{commit}"); then
    echo "unknown base revision: $base" >&2
    exit 2
  fi
  if [[ $base_commit != "$(git rev-parse --verify --quiet 'HEAD^{commit}' || true)" ]] &&
    [[ -n $(git ls-tree --name-only "$base_commit" -- "$pins") ]]; then
    trusted=$(git show "$base_commit:$pins")
  fi
fi

published() {
  curl --proto '=https' --tlsv1.2 -fsSL --retry 5 --retry-all-errors \
    "https://services.gradle.org/distributions/$1.sha256"
}

pinned_sum() {
  awk -v name="$1" '$2 == name { print $1 }' "$pins"
}

status=0
names=' '
row_format='^([0-9a-f]{64})  (gradle-[0-9A-Za-z.-]+(-wrapper\.jar|-(bin|all)\.zip))$'
while IFS= read -r row || [[ -n $row ]]; do
  if [[ ! $row =~ $row_format ]]; then
    echo "$pins: not a '<sha256>  <gradle file>' row: $row" >&2
    exit 1
  fi
  sum=${BASH_REMATCH[1]}
  name=${BASH_REMATCH[2]}
  if [[ $names == *" $name "* ]]; then
    echo "$pins: $name is pinned twice" >&2
    exit 1
  fi
  names+="$name "
  if ! grep -qxF -- "$row" <<<"$trusted"; then
    expected=$(published "$name")
    if [[ "$sum" != "$expected" ]]; then
      echo "$pins: $sum is not $name's published SHA-256 ($expected)" >&2
      status=1
    fi
  fi
done <"$pins"

jars=$(git ls-files -- '*gradle-wrapper*.jar')
if [[ -z "$jars" ]]; then
  echo "no committed gradle-wrapper.jar" >&2
  exit 1
fi
while IFS= read -r jar; do
  properties="${jar%.jar}.properties"
  if [[ "$(basename "$jar")" != gradle-wrapper.jar || ! -f "$properties" ]]; then
    echo "$jar: not a wrapper jar beside its gradle-wrapper.properties" >&2
    status=1
    continue
  fi
  url=$(sed -n 's/^distributionUrl=//p' "$properties" | sed 's/\\:/:/g')
  if [[ ! $url =~ ^https://services\.gradle\.org/distributions/(gradle-[0-9A-Za-z.-]+-(bin|all))\.zip$ ]]; then
    echo "$properties: distributionUrl is not a services.gradle.org distribution: $url" >&2
    status=1
    continue
  fi
  distribution=${BASH_REMATCH[1]}
  version=${distribution#gradle-}
  version=${version%-*}

  expected=$(pinned_sum "gradle-$version-wrapper.jar")
  if [[ -z $expected ]]; then
    echo "$pins: no row for gradle-$version-wrapper.jar, which $jar needs" >&2
    status=1
    continue
  fi
  actual=$(sha256sum "$jar" | cut -d' ' -f1)
  if [[ "$actual" != "$expected" ]]; then
    echo "$jar: SHA-256 $actual is not Gradle $version's wrapper jar ($expected)" >&2
    status=1
  fi

  expected=$(pinned_sum "$distribution.zip")
  if [[ -z $expected ]]; then
    echo "$pins: no row for $distribution.zip, which $properties needs" >&2
    status=1
    continue
  fi
  pinned=$(sed -n 's/^distributionSha256Sum=//p' "$properties")
  if [[ "$pinned" != "$expected" ]]; then
    echo "$properties: distributionSha256Sum '${pinned}' is not $distribution.zip's SHA-256 ($expected)" >&2
    status=1
  fi
done <<<"$jars"
exit "$status"
