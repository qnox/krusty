#!/usr/bin/env bash
# A `RUSTC_WORKSPACE_WRAPPER` that holds back the crates named in KRUSTY_UNPIPELINED_CRATES
# (space-separated `--crate-name`s) from Cargo's pipelining: their dependents start when the crate
# has finished compiling, not when its metadata is written.
#
# Cargo starts a library's dependents as soon as rustc reports the `.rmeta` artifact, and rustc
# reports it halfway: after it, the same process still collects monomorphizations and lowers
# them to LLVM IR with the whole type context alive. For the krusty library that window is its
# memory peak, about 6 GB, and pipelining puts the frontends of krusty-jvm, krusty-native,
# krusty-wasm and krusty-build (another 2.7 GB) inside it, which an 8 GB runner cannot hold.
# Without the report Cargo waits for the process to exit, as it does for a crate it cannot
# pipeline. The `.rmeta` file itself is still written; only the notification is withheld.
#
# Every other crate, and every other line rustc writes, passes through unchanged.
set -euo pipefail

crate=
args=("$@")
for ((i = 1; i < ${#args[@]}; i++)); do
  if [[ ${args[i - 1]} == --crate-name ]]; then
    crate=${args[i]}
    break
  fi
done

if [[ -z $crate || " ${KRUSTY_UNPIPELINED_CRATES:-} " != *" $crate "* ]]; then
  exec "$@"
fi

# rustc writes its JSON messages, the artifact notifications among them, to stderr; stdout is
# passed through untouched on descriptor 3.
# Under pipefail the pipeline fails with rustc's status; the filter itself never fails.
{ "$@" 2>&1 1>&3 3>&- | { grep -v --line-buffered -E '^\{"\$message_type":"artifact","artifact":"[^"]*","emit":"metadata"\}$' || true; } >&2; } 3>&1
