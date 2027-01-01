# A generic reference to a file-private Kotlin/Wasm 2.0.0 function

The factory returns Kotlin's `KFunction2` reference to a private top-level
function as an ordinary function value. The archive records the same callable
and reflection target, two unbound values, and one type argument naming the
factory's own type parameter. The consumer invokes two applications and checks
both the preserved value and the new segment ID.

The test builds the archive at run time from the sources here (or the shared program's library module) with Kotlin 2.0.0, `kotlinc-js -Xwasm` and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No archive is committed.
