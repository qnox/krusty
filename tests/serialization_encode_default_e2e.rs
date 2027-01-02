//! `@EncodeDefault` takes the encoder out of the decision to write an element that holds its
//! default. The program is `tests/box_regressions/serialization/encodeDefault.kt`, which every lane
//! runs.

use super::serialization_test_support::both_compilers_box;

/// The shared regression program, compiled by krusty and kotlinc and run on the JVM.
#[test]
fn the_shared_encode_default_program_runs_on_the_jvm() {
    const MAIN: &str = include_str!("box_regressions/serialization/encodeDefault.kt");
    assert_eq!(both_compilers_box(MAIN, "encode_default"), "OK");
}
