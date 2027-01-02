//! A serializer class named by `@Serializable(with = …)`, on a property or on its type, is cached
//! in `$childSerializers` as kotlinc caches it. krusty constructed it at every use. The program is
//! `tests/box_regressions/serialization/namedSerializerClass.kt`, which every lane runs and the
//! JVM conformance lane compares byte for byte.

use super::serialization_test_support::both_compilers_box;

const SHARED: &str = include_str!("box_regressions/serialization/namedSerializerClass.kt");

#[test]
fn the_shared_named_serializer_class_program_runs_on_the_jvm() {
    assert_eq!(both_compilers_box(SHARED, "named_serializer_class"), "OK");
}
