//! A callable reference converts to a suspend function type only where it is itself the expected
//! value or a call's argument. As the value a lambda produces it must already be suspend, and
//! kotlinc reports the non-suspend candidate as inapplicable at the reference.

use super::common;

#[test]
fn a_reference_returned_from_a_lambda_is_not_converted_to_a_suspend_type() {
    let source = r#"fun len(s: String): Int = s.length
val inferred: suspend (String) -> Int = run { ::len }
val explicit: suspend (String) -> Int = run<suspend (String) -> Int> { ::len }
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn a_reference_converts_to_a_suspend_type_as_the_value_itself() {
    let source = r#"fun len(s: String): Int = s.length
suspend fun slen(s: String): Int = s.length
val direct: suspend (String) -> Int = ::len
val parenthesized: suspend (String) -> Int = (::len)
val branches: suspend (String) -> Int = if (true) ::len else ::len
val suspendResult: suspend (String) -> Int = run { ::slen }
fun box(): String = "OK"
"#;
    assert_eq!(common::expect_box_run_with_stdlib(source, "Main"), "OK");
}
