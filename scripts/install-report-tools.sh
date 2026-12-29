#!/usr/bin/env bash
# Put the converters behind the JUnit and SARIF reports (docs/TEST_HARNESS.md) on PATH in a CI job
# that has a Rust toolchain (and Go, for errorformat). A converter that is already installed is kept.
#
#   scripts/install-report-tools.sh cargo2junit clippy-sarif
set -euo pipefail

for tool in "$@"; do
  case "$tool" in
    cargo2junit) version=0.1.15 ;;
    clippy-sarif) version=0.8.0 ;;
    errorformat)
      # A Go program without releases, pinned to a commit.
      command -v errorformat >/dev/null 2>&1 || GOBIN="$HOME/.cargo/bin" go install \
        github.com/reviewdog/errorformat/cmd/errorformat@v0.0.0-20261224070453-de3c288cc8c5
      continue ;;
    *) echo "install-report-tools: no version pinned for $tool" >&2; exit 2 ;;
  esac
  command -v "$tool" >/dev/null 2>&1 || cargo install --locked --quiet "$tool@$version"
done
