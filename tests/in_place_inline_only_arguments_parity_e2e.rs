//! Bytecode parity against kotlinc for `@InlineOnly` arguments evaluated in place.

use super::common;

const SOURCE: &str = include_str!("box_regressions/inPlaceInlineOnlyArguments.kt");

#[test]
fn in_place_inline_only_arguments_match_kotlinc_bytes() {
    let classes =
        common::classes_against_kotlinc_module(&[("InPlaceInlineOnlyArguments.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn class_const_in_inline_only_call_matches_kotlinc_bytes() {
    let source = include_str!("box_regressions/classConstInPlaceInlineOnlyArgument.kt");
    let classes = common::classes_against_kotlinc_module(&[(
        "ClassConstInPlaceInlineOnlyArgument.kt",
        source,
    )]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn enum_value_of_in_inline_only_calls_matches_kotlinc_bytes() {
    let source = include_str!("box_regressions/enumValueOfInPlaceInlineOnlyArguments.kt");
    let classes = common::classes_against_kotlinc_module(&[(
        "EnumValueOfInPlaceInlineOnlyArguments.kt",
        source,
    )]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
