# A terminal inline statement in a suspend member

Kotlin/Wasm 2.0.0 compiles `Producer.kt`. The interface implementation ends with an inline call
whose lambda suspends and returns from the member after resumption. The consumer checks that
execution stops at the suspension and completes after resuming the stored continuation.

The test builds the archive at run time from the sources here with Kotlin 2.0.0, `kotlinc-js -Xwasm`
and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No
archive is committed.
