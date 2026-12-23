//! `RangeToHandler` optimizes `start..x.size - 1` / `start..x.length - 1` to an exclusive
//! upper bound on the JVM for signed primitive arrays, `List`/`Set`/`Map` (and mutable
//! counterparts), `CharSequence`, and `String`.
// PLATFORM: complete JVM class inventory and raw artifact comparison.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/rangeUpperBoundMinusOne.kt");

#[test]
fn range_upper_bound_minus_one_matches_kotlinc() {
    let classes =
        common::classes_against_kotlinc_module(&[("rangeUpperBoundMinusOne.kt", PROGRAM)]);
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
fn range_upper_bound_minus_one_runs_like_kotlinc() {
    common::expect_box_same_as_kotlinc(PROGRAM, "RangeUpperBoundMinusOne");
}
