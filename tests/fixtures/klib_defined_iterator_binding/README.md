# A named iterator-loop binding from Kotlin/Wasm 2.0.0

This platform-specific fixture exercises the Kotlin/Wasm 2.0.0 serialized
iterator loop. The inner loop block opens with a `DEFINED` variable whose
initializer calls `next` without a call origin. The two loops use member and
extension operators. The consumer checks empty iteration, ordinary exhaustion,
and a loop that encounters both `continue` and `break`.

The test builds the archive at run time from the sources here (or the shared program's library module) with Kotlin 2.0.0, `kotlinc-js -Xwasm` and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No archive is committed.
