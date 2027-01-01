//! A reference to a `const val` used as a function value reads the constant whatever value it is
//! bound to, as kotlinc's reference class does. The portable program runs on every backend through
//! the shared regression inventory; here the JVM classes are compared with kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/constPropertyFunctionReference.kt");

#[test]
fn a_function_valued_reference_to_a_const_property_matches_kotlinc_and_runs() {
    assert_eq!(
        common::expect_box_run_with_stdlib(SOURCE, "ConstPropertyReference"),
        "OK"
    );
    common::assert_classes_identical_to_kotlinc_jdk(
        "ConstPropertyReference",
        SOURCE,
        &[
            "Constants",
            "Holder",
            "Holder$Companion",
            "ConstPropertyReferenceKt",
            "ConstPropertyReferenceKt$box$fromObject$1",
            "ConstPropertyReferenceKt$box$fromValue$1",
            "ConstPropertyReferenceKt$box$fromCompanion$1",
            "ConstPropertyReferenceKt$box$property$1",
        ],
    );
}
