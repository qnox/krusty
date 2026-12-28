//! A generated `equals` compares a property of value class type as `==` does: two nullable carriers
//! are null-checked before the class's `equals-impl0`, in data classes and value classes alike.
// PLATFORM: complete JVM class inventory and raw artifact comparison.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/valueClassPropertyEquality.kt");

#[test]
fn the_property_equality_program_matches_kotlin() {
    let program = common::portable_sources::for_jvm(PROGRAM);
    let classes =
        common::classes_against_kotlinc_module(&[("valueClassPropertyEquality.kt", &program)]);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>(),
        "complete class inventory"
    );
    let differences = classes
        .reference
        .iter()
        .filter_map(|(name, reference)| {
            let ours = &classes.krusty[name];
            (reference != ours).then(|| common::exact_class_difference(name, reference, ours))
        })
        .collect::<Vec<_>>();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn the_property_equality_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(
        &common::portable_sources::for_jvm(PROGRAM),
        "ValueClassPropertyEquality",
    );
}
