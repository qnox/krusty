# Kotlin/Wasm 2.3.20 safe calls on non-null snapshots

Kotlin/Wasm JS 2.3.20 wrote `smartCastSafe.klib` from the `lib` module of
`tests/box_regressions/multimodule/dependencySafeCallOnNonNullSnapshot.kt`. Each safe call still
checks a compiler temporary against null, even though its initializer smart-casts the receiver
and the temporary is typed non-null. The selectors exercise a reference, a primitive and a
function value. The `main` module of the same program checks both receiver paths and that the
callback executes once.

The test builds the archive at run time from the sources here (or the shared program's library module) with Kotlin 2.3.20, `kotlinc-js -Xwasm` and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No archive is committed.
