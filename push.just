# Pre-push-only task caching. Explicit `just test` runs remain uncached.
set shell := ["bash", "-uc"]
set unstable
set lists

tracked := split(`git ls-files`)
# Loading this module runs these probes for every recipe of the justfile, `just version` included,
# and runners that only package or unpack a build have no Rust toolchain. A missing tool leaves the
# key without its version line; `./run-tests.sh` then fails on its own, which a stale hit cannot hide.
toolchain := `{ rustc -vV && cargo -V && just --version && java -version 2>&1; } 2>/dev/null || true`
environment := `env | LC_ALL=C sort | sed -nE '/^(CARGO_BUILD_TARGET|CARGO_INCREMENTAL|JAVA_HOME|KRUSTY_[^=]*|MACOSX_DEPLOYMENT_TARGET|PATH|RUSTFLAGS|RUSTUP_TOOLCHAIN)=/p'`

[cache(extra=toolchain + environment, inputs=tracked)]
[script]
test:
    ./run-tests.sh
