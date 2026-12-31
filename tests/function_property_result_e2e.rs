//! Calling a function-typed property of a generic class reads the result at the receiver's type
//! arguments, so it is unboxed and cast as kotlinc does.

use super::common;

#[test]
fn a_function_property_result_is_read_at_the_call_site_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "FunctionPropertyResultAtTheCallSite",
        include_str!("box_regressions/functionPropertyResultAtTheCallSite.kt"),
        &[
            "FunctionPropertyResultAtTheCallSiteKt",
            "L",
            "M",
            "H",
            "R",
            "V",
            "Box",
            "Base",
            "Sub",
            "Holder",
        ],
    );
}

#[test]
fn an_enhanced_function_result_is_checked_before_its_cast_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "FunctionValueResultCheckedBeforeItsCast",
        include_str!("box_regressions/functionValueResultCheckedBeforeItsCast.kt"),
        &["FunctionValueResultCheckedBeforeItsCastKt", "Scope"],
    );
}
