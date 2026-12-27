# A constructor captures an inherited member reference

Kotlin/Wasm 2.0.0 serializes the Kotlin reference `::increment` in
`Queue.callback` as a classic `KFunction0<Unit>` bound to the exact `Queue`
instance. Its signature names the member through `Queue`, while the linked
declaration is owned by `Counter`. The two callback values must keep their own
receivers. A reference captured directly in `Counter` also runs.

The test builds the archive at run time from the sources here (or the shared program's library module) with Kotlin 2.0.0, `kotlinc-js -Xwasm` and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No archive is committed.
