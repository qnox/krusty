//! A generic constructor reference keeps the contextual result a type parameter in scope fixes.

use super::common;

/// `T` is the enclosing function's own type parameter, so the expected `Box<T?>` is not an open
/// call variable: the reference must keep it rather than re-infer `Box<Nothing?>` from its
/// `Nothing?` parameter. Byte parity with kotlinc is not asserted: kotlinc emits the reference
/// class for the parameter as `T`, which is a separate difference.
const PROGRAM: &str = r#"
class Box<T>(val v: T)
fun <T> factory(): (Nothing?) -> Box<T?> = ::Box
fun box(): String {
    val b = factory<Int>()(null)
    return if (b.v == null) "OK" else "fail"
}
"#;

#[test]
fn a_type_parameter_in_scope_keeps_the_contextual_result() {
    assert_eq!(
        common::expect_box_run_with_stdlib(
            PROGRAM,
            "GenericConstructorReferenceFixedTypeParameter"
        ),
        "OK"
    );
}
