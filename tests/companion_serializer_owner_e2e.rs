//! A `@Serializable` companion object declares the only `serializer()` on itself. The program is
//! `tests/box_regressions/serialization/serializableCompanionSerializer.kt`, which every lane runs.

use super::serialization_test_support::both_compilers_box;

/// The shared regression program, compiled by krusty and kotlinc and run on the JVM.
#[test]
fn the_shared_companion_serializer_program_runs_on_the_jvm() {
    const MAIN: &str =
        include_str!("box_regressions/serialization/serializableCompanionSerializer.kt");
    assert_eq!(
        both_compilers_box(MAIN, "serializable_companion_owner"),
        "OK"
    );
}
