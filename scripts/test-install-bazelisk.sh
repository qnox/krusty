#!/usr/bin/env bash
# Offline contract of scripts/install-bazelisk.sh: a runner's own `bazel` is left alone, its
# `bazelisk` becomes `bazel`, and a runner with neither gets the pinned release, or nothing if the
# download does not match its checksum.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0
fail() { echo "FAIL: $*" >&2; failed=$((failed + 1)); }

# A PATH holding only what the script uses, so no Bazel of the host's is found.
mkdir "$work/bin"
for tool in bash env mkdir ln mktemp chmod mv rm cut cat; do
  ln -s "$(PATH=/usr/bin:/bin command -v $tool)" "$work/bin/$tool"
done
stub() {
  printf '#!/usr/bin/env bash\n%s\n' "$2" > "$work/bin/$1"
  chmod +x "$work/bin/$1"
}
stub uname 'echo x86_64'
stub curl 'while [ "$1" != -o ]; do shift; done; echo downloaded > "$2"; echo "${@: -1}" >> "$CURLS"'
pinned=37c6c243a5a0d2cb6a16a74012c108c47ae9eb5c0455251881e66e7f393a4ce1
stub sha256sum 'echo "${SUM}  $1"'

install() {
  : > "$work/path"
  : > "$work/curls"
  PATH="$work/bin" KRUSTY_TOOLS_DIR="$work/tools" GITHUB_PATH="$work/path" CURLS="$work/curls" \
    "$repo/scripts/install-bazelisk.sh" "$@" 2> "$work/err"
}
dir="$work/tools/bazelisk/1.31.0"
url=https://github.com/bazelbuild/bazelisk/releases/download/v1.31.0/bazelisk-linux-amd64

stub bazel 'exit 0'
SUM=$pinned install 1.31.0 || fail "a runner with bazel was refused"
[[ ! -s $work/path && ! -s $work/curls && ! -e $dir ]] || fail "a runner with bazel was changed"
rm "$work/bin/bazel"

stub bazelisk 'exit 0'
SUM=$pinned install 1.31.0 || fail "a runner with bazelisk was refused"
[[ $(cat "$work/path") == "$dir" && $dir/bazel -ef $work/bin/bazelisk && ! -s $work/curls ]] ||
  fail "the runner's bazelisk did not become bazel"
rm -rf "$work/bin/bazelisk" "$work/tools"

if SUM=0000 install 1.31.0; then
  fail "a download with the wrong checksum was accepted"
fi
[[ $(cat "$work/err") == "install-bazelisk: Bazelisk 1.31.0 has SHA-256 0000, not the pinned $pinned" ]] ||
  fail "unexpected refusal: $(cat "$work/err")"
[[ ! -e $dir/bazel && ! -s $work/path ]] || fail "a refused download was installed"

SUM=$pinned install 1.31.0 || fail "the pinned release was refused: $(cat "$work/err")"
[[ -x $dir/bazel && $(cat "$work/path") == "$dir" && $(cat "$work/curls") == "$url" ]] ||
  fail "the pinned release was not installed from $url"

SUM=$pinned install 1.31.0 || fail "an installed release was refused"
[[ $(cat "$work/path") == "$dir" && ! -s $work/curls ]] || fail "an installed release was not reused"

if SUM=$pinned install 9.9.9; then
  fail "an unpinned version was accepted"
fi
[[ $(cat "$work/err") == "install-bazelisk: no pinned checksum for Bazelisk 9.9.9 on x86_64; add its SHA-256 to this script" ]] ||
  fail "unexpected refusal: $(cat "$work/err")"

[ "$failed" -eq 0 ] || { echo "install-bazelisk: $failed failed assertions" >&2; exit 1; }
echo "install-bazelisk: ok"
