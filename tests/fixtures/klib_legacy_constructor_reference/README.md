# A constructor reference from Kotlin/Wasm 2.0.0

Kotlin/Wasm 2.0.0 serializes the `::Product` argument to `let` as a classic
`KFunction1<Int, Product>` reference. Its invocation and reflection symbols
identify the same constructor, and its sole argument slot remains unbound.
The consumer checks the null path and two distinct allocations.

The test builds the archive at run time from the sources here (or the shared program's library module) with Kotlin 2.0.0, `kotlinc-js -Xwasm` and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No archive is committed.
