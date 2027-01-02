//! A value class merged with a branch that never returns is boxed as that class, as kotlinc does.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassBesideDivergingBranch.kt");

#[test]
fn a_value_class_beside_a_diverging_branch_boxes_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassBesideDivergingBranch",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &["ValueClassBesideDivergingBranchKt", "Count", "Name"],
    );
}

/// An elvis over an inlined `let` differs from kotlinc in its null check for any types, so only
/// what it prints is compared here.
#[test]
fn a_nested_let_elvis_beside_another_value_class_boxes_as_its_own() {
    let source = r#"
@JvmInline value class C(val r: Int)
@JvmInline value class S(val s: String)
fun nth(): Nothing = throw IllegalStateException("n")
fun f(n: Int): Any = if (n == 0) C(15) else (n as? Int)?.let { S("s$it") } ?: nth()
fun box(): String {
    val got = "${f(0)};${f(3)}"
    return if (got == "C(r=15);S(s=s3)") "OK" else got
}
"#;
    assert_eq!(
        common::compile_and_run_with_stdlib(source, "NestedLetElvis"),
        Some("OK".to_string())
    );
}
