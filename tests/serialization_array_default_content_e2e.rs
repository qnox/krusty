//! An array element with a default is omitted when its contents equal the default's, as kotlinc
//! compares them. The program is
//! `tests/box_regressions/serialization/arrayDefaultContent.kt`, which every lane runs.

use super::serialization_test_support::both_compilers_box;

/// The shared regression program, compiled by krusty and kotlinc and run on the JVM.
#[test]
fn the_shared_array_default_program_runs_on_the_jvm() {
    const MAIN: &str = include_str!("box_regressions/serialization/arrayDefaultContent.kt");
    assert_eq!(both_compilers_box(MAIN, "array_default_content"), "OK");
}
