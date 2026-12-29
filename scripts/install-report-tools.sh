#!/usr/bin/env bash
# Put the converters behind the JUnit and SARIF reports (docs/TEST_HARNESS.md) on PATH in a CI job
# that has a Rust toolchain. A converter that is already installed is kept.
#
#   scripts/install-report-tools.sh cargo2junit clippy-sarif
set -euo pipefail

for tool in "$@"; do
  case "$tool" in
    cargo2junit) version=0.1.15 ;;
    clippy-sarif) version=0.8.0 ;;
    *) echo "install-report-tools: no version pinned for $tool" >&2; exit 2 ;;
  esac
  command -v "$tool" >/dev/null 2>&1 || cargo install --locked --quiet "$tool@$version"
done
