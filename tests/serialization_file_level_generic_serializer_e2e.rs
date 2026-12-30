//! `@file:UseSerializers` naming a serializer class: every type it serves in the file's
//! serializable properties constructs it, with that occurrence's type-argument serializers when the
//! class is generic. krusty selected a constructor only for serializers a `@Serializable(with = …)`
//! annotation named, so the file was rejected as not yet supported.
//!
//! The program is `tests/box_regressions/serialization/fileLevelGenericSerializer.kt`, which every
//! lane runs.

use super::serialization_test_support::both_compilers_box;

const SHARED: &str =
    include_str!("box_regressions/serialization/fileLevelGenericSerializer.kt");

#[test]
fn the_shared_file_level_serializer_program_runs_on_the_jvm() {
    assert_eq!(
        both_compilers_box(SHARED, "file_level_generic_serializer"),
        "OK"
    );
}
