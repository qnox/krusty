//! A cast over a return-only generic operand (`take(a) as? Int`) infers the operand's formal from
//! the cast target. The portable half of this lives in `box_regressions/castOperandReturnOnlyFormal.kt`.

use super::common;

// PLATFORM-SPECIFIC: with the formal bound to `Int`, the JVM erases the generic call's result and
// answers `as? Int` over a `String` with `null`, while Native and Wasm insert a checked cast at the
// call and throw `ClassCastException`. The JVM answer is the one kotlinc produces here.
const MISMATCHING_SAFE_CAST: &str = "\
@Suppress(\"UNCHECKED_CAST\")
fun <T> take(x: Any?): T = x as T

fun asSafeInt(a: Any?): Int? = take(a) as? Int

fun box(): String {
    if (asSafeInt(\"s\") != null) return \"mismatch\"
    if (asSafeInt(3) != 3) return \"match\"
    return \"OK\"
}
";

#[test]
fn safe_cast_of_return_only_generic_operand_answers_null_on_a_type_mismatch() {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    let reference = common::kotlinc_box_result(MISMATCHING_SAFE_CAST);
    assert_eq!(
        reference, "OK",
        "kotlinc answers the mismatch with null on the JVM"
    );
    assert_eq!(
        common::expect_box_run(
            MISMATCHING_SAFE_CAST,
            "CastOperandReturnOnlyFormal",
            &[stdlib],
            Some(jdk.as_path()),
        ),
        reference,
    );
}
