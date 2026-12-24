# Secondary construction of a dependency value class

The producer and all consumer assertions live in
`tests/box_regressions/multimodule/dependencyValueClassSecondaryConstruction.kt`.
Kotlin/Wasm 2.0.0 produced this archive from the `lib` module after applying the
Wasm expansion of `OPTIONAL_JVM_INLINE_ANNOTATION`. The archive guard runs the
same `main` module's `box()` via an executable entry point.

The test builds the archive at run time from the sources here (or the shared program's library module) with Kotlin 2.0.0, `kotlinc-js -Xwasm` and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No archive is committed.
