#!/usr/bin/env bash
# Replace crates/krusty-native/libc with the header directories of a Zig release.
#
#   scripts/update-libc-headers.sh <zig-version>
#
# The release tarball is fetched from ziglang.org and checked against the SHA-256 the release index
# publishes for it, then the directories named in crates/krusty-native/libc/README.md are copied
# unchanged. Review the resulting diff: it is the change in the headers krusty reads.
set -euo pipefail

version="${1:?usage: $0 <zig-version>}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dest="$root/crates/krusty-native/libc"
dirs=(generic-glibc any-linux-any x86-linux-gnu x86-linux-any aarch64-linux-gnu aarch64-linux-any)

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

index="$work/index.json"
curl -fsSL https://ziglang.org/download/index.json -o "$index"
read -r url sha < <(python3 -I - "$index" "$version" <<'PY'
import json, sys
release = json.load(open(sys.argv[1]))[sys.argv[2]]["src"]
print(release["tarball"], release["shasum"])
PY
)
curl -fsSL "$url" -o "$work/zig.tar.xz"
echo "$sha  $work/zig.tar.xz" | sha256sum -c - >/dev/null

mkdir "$work/src"
tar -xJf "$work/zig.tar.xz" -C "$work/src" --strip-components=1 \
  --wildcards '*/lib/libc/include' '*/lib/libc/glibc/LICENSES' '*/LICENSE'

rm -rf "$dest/include"
mkdir -p "$dest/include"
for dir in "${dirs[@]}"; do
  cp -R "$work/src/lib/libc/include/$dir" "$dest/include/$dir"
done
cp "$work/src/lib/libc/glibc/LICENSES" "$dest/LICENSES.glibc"
cp "$work/src/LICENSE" "$dest/LICENSE.zig"
printf '%s\n%s  %s\n' "Zig $version" "$sha" "$url" > "$dest/SOURCE"
