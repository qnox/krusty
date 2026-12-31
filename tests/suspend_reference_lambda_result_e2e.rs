//! A callable reference converts to a suspend function type only where it is itself the expected
//! value or a call's argument. As the value of a lambda whose result type is still being inferred it must already be
//! suspend, and kotlinc reports the non-suspend candidate as inapplicable at the reference.

use super::common;

#[test]
fn a_reference_returned_where_the_result_is_inferred_is_not_converted_to_a_suspend_type() {
    let source = r#"fun len(s: String): Int = s.length
val inferred: suspend (String) -> Int = run { ::len }
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn a_reference_converts_to_a_suspend_type_where_the_result_type_is_known() {
    let source = include_str!("box_regressions/SuspendReferenceConvertedWhereResultTypeIsKnown.kt");
    assert_eq!(common::expect_box_run_with_stdlib(source, "Main"), "OK");
}

// A suspend reference needs no conversion where the result is inferred. It stays outside the shared
// regression inventory because kotlinc casts `run`'s result to `KFunction` before the expected type.
#[test]
fn a_suspend_reference_returned_where_the_result_is_inferred_is_accepted() {
    let source = r#"suspend fun slen(s: String): Int = s.length
val suspendResult: suspend (String) -> Int = run { ::slen }

fun box(): String = if (suspendResult.hashCode() == 0) "unused" else "OK"
"#;
    assert_eq!(common::expect_box_run_with_stdlib(source, "Main"), "OK");
}
