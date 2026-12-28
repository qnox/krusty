# Data class copy defaults from Kotlin/Wasm 2.3.20

Kotlin/Wasm 2.3.20 serializes defaults for the data class's `copy` method as
reads of the original instance's private backing fields. The consumer checks
omissions in different parameter slots on two instances, and a call that
supplies every argument.

The test builds the archive at run time from the sources here (or the shared program's library module) with Kotlin 2.3.20, `kotlinc-js -Xwasm` and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No archive is committed.
