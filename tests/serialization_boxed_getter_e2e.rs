//! `write$Self` reads an overriding property through its getter, which returns the wrapper when the
//! property is primitive over a type parameter. The program is
//! `tests/box_regressions/serialization/boxedOverriddenPropertyGetter.kt`, which every lane runs.

use super::serialization_test_support::both_compilers_box;

/// The shared regression program, compiled by krusty and kotlinc and run on the JVM.
#[test]
fn the_shared_boxed_getter_program_runs_on_the_jvm() {
    const MAIN: &str =
        include_str!("box_regressions/serialization/boxedOverriddenPropertyGetter.kt");
    assert_eq!(both_compilers_box(MAIN, "boxed_overridden_getter"), "OK");
}
