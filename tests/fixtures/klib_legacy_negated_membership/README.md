# A negated membership from Kotlin/Wasm 2.0.0

This platform-specific archive serializes `!in` as a `Boolean.not` call with
origin `NOT_IN` on a `LongRange.contains` call with origin `IN`. The consumer
checks an interior element, both boundaries, both exterior cases, and an empty
range.

The test builds the archive at run time from the sources here (or the shared program's library module) with Kotlin 2.0.0, `kotlinc-js -Xwasm` and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No archive is committed.
