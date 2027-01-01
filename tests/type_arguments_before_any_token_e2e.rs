//! kotlinc reads `<…>` after an operand as type arguments whenever it parses as a type list,
//! whatever token follows, so `f(a < b, c > d)` is one qualifier with explicit type arguments and
//! an infix call, not two comparisons.

use super::common;

#[test]
fn two_comparisons_in_an_argument_list_read_as_type_arguments() {
    let source = r#"class B
class C
fun f(a: Boolean, b: Boolean) {}
fun g(a: Int, d: Int) {
    f(a < B, C > d 1, true)
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn comparisons_that_are_not_type_lists_stay_comparisons() {
    let source = include_str!("box_regressions/ComparisonsAreNotTypeArgumentLists.kt");
    assert_eq!(common::expect_box_run_with_stdlib(source, "Main"), "OK");
}
