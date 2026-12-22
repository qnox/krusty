use super::common;

#[test]
fn enum_entry_self_reference_and_inner_delegate_match_kotlinc() {
    let source = include_str!("box_regressions/enumEntrySelfReferenceAndInnerDelegate.kt");
    let classes = common::classes_against_kotlinc_module(&[(
        "EnumEntrySelfReferenceAndInnerDelegate.kt",
        source,
    )]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "EnumEntrySelfReferenceAndInnerDelegate");
}

#[test]
fn enum_entry_self_when_switch_matches_kotlinc() {
    let source = include_str!("box_regressions/enumEntrySelfWhenSwitch.kt");
    let classes = common::classes_against_kotlinc_module(&[("EnumEntrySelfWhenSwitch.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "EnumEntrySelfWhenSwitch");
}
