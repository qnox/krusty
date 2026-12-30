//! An array element with a default is compared with it as kotlinc compares them: by content from
//! Kotlin 2.5, which `tests/kotlinc_defects_e2e.rs` pins on both sides of that release with
//! `tests/kotlinc_defects/serializationArrayDefault.kt`. The program here is
//! `tests/box_regressions/serialization/arrayDefaultContent.kt`, which every lane runs.

use super::serialization_test_support::both_compilers_box;

/// The shared regression program, compiled by krusty and kotlinc and run on the JVM.
#[test]
fn the_shared_array_default_program_runs_on_the_jvm() {
    const MAIN: &str = include_str!("box_regressions/serialization/arrayDefaultContent.kt");
    assert_eq!(both_compilers_box(MAIN, "array_default_content"), "OK");
}
