# Early returns in secondary dependency value constructors

The complete program lives in
`tests/box_regressions/multimodule/dependencyValueClassSecondaryEarlyReturns.kt`.
Kotlin/Wasm 2.0.0 produced this archive from the prepared library module.
The archive guard compares both compilers on the complete consumer and this same
dependency, checking direct and nonlocal early returns, a lambda-local return, and
ordinary fallthrough.

The test builds the archive at run time from the shared program's library module with Kotlin 2.0.0, `kotlinc-js -Xwasm` and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No archive is committed.
