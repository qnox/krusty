//! `in` on a value of a stdlib range class compares with the range's `first` and `last`, as
//! kotlinc's `RangeContainsLowering` does; a progression, a `ClosedRange`, a smart cast value and
//! an explicit `contains` keep the call.
// PLATFORM: complete JVM class inventory and raw artifact comparison.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/rangeValueMembership.kt");

#[test]
fn the_range_value_program_matches_kotlin() {
    let classes = common::classes_against_kotlinc_module(&[("rangeValueMembership.kt", PROGRAM)]);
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
fn the_range_value_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(PROGRAM, "RangeValueMembership");
}
