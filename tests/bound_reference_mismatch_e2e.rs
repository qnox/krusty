//! A bound callable reference whose candidates all reject the expected function type still
//! resolves, and kotlinc reports the mismatch at the enclosing initializer with the reference's
//! reflection type.

use super::common;

#[test]
fn bound_member_and_constructor_references_report_the_initializer_mismatch() {
    let source = r#"
class Owner {
    fun foo(s: String): String = s
    inner class Inner(val tail: String)
}
typealias Pick = Owner.Inner
fun member(owner: Owner): Any {
    val b: (Int, String) -> String = owner::foo
    return b
}
fun constructor(owner: Owner): Any {
    val b: (Int, String) -> Owner.Inner = owner::Inner
    return b
}
fun alias(owner: Owner): Any {
    val b: (Int, String) -> Owner.Inner = owner::Pick
    return b
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn an_applicable_member_is_chosen_before_the_constructor_of_the_same_name() {
    const SRC: &str = r#"
class Owner {
    inner class Inner(val s: String)
    fun Inner(i: Int, j: Int): Int = i + j
}
fun box(): String {
    val f: (Int, Int) -> Int = Owner()::Inner
    return if (f(1, 2) == 3) "OK" else "wrong member"
}
"#;
    assert_eq!(common::expect_box_run_with_stdlib(SRC, "Main"), "OK");
}
