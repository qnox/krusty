//! A generic serializer a type use names takes the `.nullable` serializer for a nullable type
//! argument. krusty passed the argument's own serializer, so writing a `null` threw. The program is
//! `tests/box_regressions/serialization/nullableCustomSerializerArgument.kt`, which every lane runs.

use super::serialization_test_support::both_compilers_box;

const SHARED: &str =
    include_str!("box_regressions/serialization/nullableCustomSerializerArgument.kt");

#[test]
fn the_shared_nullable_argument_program_runs_on_the_jvm() {
    assert_eq!(
        both_compilers_box(SHARED, "nullable_custom_serializer_argument"),
        "OK"
    );
}
