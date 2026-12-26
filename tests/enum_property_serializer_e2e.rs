//! An enum property reaches the runtime's enum serializer factories, which are generic functions
//! of the enum class. The whole program is `tests/box_regressions/serialization/enumProperty.kt`,
//! which every lane runs; this test compiles it with krusty and kotlinc and runs it on the JVM.

use super::serialization_test_support::both_compilers_box;

#[test]
fn the_shared_enum_program_runs_on_the_jvm() {
    const MAIN: &str = include_str!("box_regressions/serialization/enumProperty.kt");
    assert_eq!(
        both_compilers_box(MAIN, "enum_property_shared_program"),
        "OK"
    );
}
