//! A Java generic member specialized by a nullable value-class argument returns that nullable type.
//! `java.util.ArrayList<Meters?>.get` is `(Meters?..Meters?)`, which is `Meters?`, so its value is
//! held boxed and a safe call on it tests it for null, as kotlinc does. krusty typed it `Meters!`,
//! unboxed it to its `int` carrier first and threw a `NullPointerException` on a null element.

use super::common;

const SRC: &str = include_str!("box_regressions/aNullJavaElementOfAValueClassRuns.kt");

const NULLABLE: &str = "fun read(values: java.util.ArrayList<String?>): Int = values[0].length\n\
    fun call(values: java.util.ArrayList<String?>): Int = values.get(0).length\n\
    fun stored(values: java.util.ArrayList<String?>): Int { val x = values.get(0); return x.length }\n";

#[test]
fn a_nullable_java_element_keeps_its_value_class_box_and_null_test() {
    let built = common::compare_with_kotlinc_plugin_jdk(
        "ValueClassJavaNullableElement",
        &common::portable_sources::for_jvm(SRC),
        "ValueClassJavaNullableElementKt",
        "25",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    for method in [
        "public static final java.lang.Integer safeCall(java.util.ArrayList<Meters>)",
        "public static final int elvis(java.util.ArrayList<Meters>)",
        "public static final Meters stored(java.util.ArrayList<Meters>)",
        "public static final java.lang.String label(java.util.ArrayList<Label>)",
    ] {
        let reference = common::method_instructions(&built.reference, method);
        assert!(!reference.is_empty(), "kotlinc writes {method}");
        assert_eq!(
            common::method_instructions(&built.krusty, method),
            reference,
            "{method}"
        );
    }
}

#[test]
fn a_nullable_java_element_rejects_an_unsafe_call() {
    common::assert_errors_match_kotlinc(&[("main.kt", NULLABLE)], &[]);
}
