//! A `A?::name` qualifier offers only what accepts `null`, as in kotlinc.

use super::common;

const SOURCE: &str = include_str!("box_regressions/referenceOnNullableClassifier.kt");

#[test]
fn a_nullable_qualifier_selects_the_nullable_extension() {
    for class in [
        "ReferenceOnNullableClassifierKt",
        "ReferenceOnNullableClassifierKt$box$plus$1",
        "ReferenceOnNullableClassifierKt$box$twice$1",
        "ReferenceOnNullableClassifierKt$box$hash$1",
    ] {
        common::byte_diff_against_kotlinc_cp(
            "ReferenceOnNullableClassifier",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

#[test]
fn a_member_reached_through_a_nullable_qualifier_is_an_error() {
    let source = r#"
class A {
    fun foo(x: Int) = x
    val bar = 1
}
fun adapted() {
    val f: (A?, Int) -> Int = A?::foo
}
fun inferred() {
    val f = A?::foo
}
fun property() {
    val f = A?::bar
}
fun expectedProperty() {
    val f: (A?) -> Int = A?::bar
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}
