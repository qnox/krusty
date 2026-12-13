//! Renamed special function overrides (such as `MutableList.removeAt` -> `remove`) emit the
//! final typed special bridge first, followed by an erased synthetic forwarding bridge when the
//! erased return descriptor differs, and preserve generic signatures on non-scalar special bridges.

use std::collections::BTreeSet;

use super::common;

const FIXTURE: &str = include_str!("box_regressions/renamedSpecialFunctionBridges.kt");

#[test]
fn renamed_special_function_bridges_match_kotlinc() {
    let source = common::portable_sources::for_jvm(FIXTURE);
    common::expect_box_same_as_kotlinc(&source, "RenamedSpecialFunctionBridges");

    let classes =
        common::classes_against_kotlinc_module(&[("RenamedSpecialFunctionBridges.kt", &source)]);
    let expected_classes: BTreeSet<&str> = classes.reference.keys().map(String::as_str).collect();
    let actual_classes: BTreeSet<&str> = classes.krusty.keys().map(String::as_str).collect();
    assert_eq!(
        actual_classes, expected_classes,
        "class inventory mismatch against kotlinc"
    );

    for class in [
        "IT",
        "Z",
        "S",
        "MyListString",
        "MyListInt",
        "MyListNullInt",
        "MyListGeneric",
        "MyListBounded",
        "MyListNested",
        "MyListLong",
        "MyListIT",
        "MyListZ",
        "MyListNullZ",
        "MyListS",
        "MyListUInt",
        "RenamedSpecialFunctionBridgesKt",
    ] {
        let reference = classes.reference.get(class).expect("kotlinc class");
        let ours = classes.krusty.get(class).expect("krusty class");
        assert!(
            reference == ours,
            "{}",
            common::exact_class_difference(class, reference, ours)
        );
    }
}
