# A nullable mutable loop receiver in a Kotlin/Wasm 2.0.0 archive

The loop tests a mutable local `N?` for non-null before reading its property
and repeating that read in the assignment's right operand. The serialized
receivers still carry the nullable type. The consumer checks an initially
null link, traversal to a live node, and traversal whose last link is null.

The test builds the archive at run time from the sources here (or the shared program's library module) with Kotlin 2.0.0, `kotlinc-js -Xwasm` and that release's Wasm JS standard library (`tests/common/reference_targets/fixture_klib.rs`). No archive is committed.
