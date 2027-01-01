//! The classes nested in a local class name their delegate and member lambdas as kotlinc does.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/localNestedClassDelegateLambda.kt");

#[test]
fn a_local_classs_nested_class_names_its_lambdas_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "LocalNestedDelegate",
        PROGRAM,
        &[
            "LocalNestedDelegateKt$f$H$I",
            "LocalNestedDelegateKt$f$H",
            "LocalNestedDelegateKt",
        ],
    );
}
