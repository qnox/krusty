//! Native passes a cast or an `is` of an object of exactly the named class in the frame, and
//! raises `!!`'s failure from the frame's shared null block. Each program is checked against the
//! JVM first, so the answer is Kotlin's.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};
use super::native_flow_proven_casts_e2e::runtime_relocations;
use super::native_frame_objects_e2e::native_object;

const CASTS: &str = include_str!("box_regressions/CastsOfExactAndOtherClasses.kt");

/// Two `!!` in one frame: one raiser between them, and no call on the path that passes.
const TWO_ASSERTIONS: &str = include_str!("box_regressions/TwoNotNullAssertions.kt");

#[test]
fn casts_and_checks_answer_as_kotlin_does_for_every_class() {
    expect_box_ok_with_stdlib(CASTS, "ExactAndOtherClasses");
    expect_native_box(CASTS, "ExactAndOtherClasses", "OK");
}

/// `null as T` is a `NullPointerException` here and on the JVM, raised on the cast's cold path.
/// PLATFORM-SPECIFIC: kotlinc-wasm raises `ClassCastException`, so the shared program
/// `CastsOfExactAndOtherClasses.kt` asks only that the cast fails.
const NULL_CASTS: &str = r#"
class Base

fun raises(block: () -> Unit): Boolean =
    try {
        block()
        false
    } catch (e: NullPointerException) {
        true
    }

fun box(): String {
    val missing: Any? = null
    return if (raises { missing as Base } && raises { missing as Int }) "OK" else "passed"
}
"#;

#[test]
fn a_cast_of_null_raises_the_platform_failure() {
    expect_box_ok_with_stdlib(NULL_CASTS, "NullCasts");
    expect_native_box(NULL_CASTS, "NullCasts", "OK");
}

/// A cast to a plain type parameter is unchecked, so naming `Nothing?` for it lets a value through,
/// inlined or not. `as? Nothing` answers `null` for every value.
/// PLATFORM-SPECIFIC: kotlinc-wasm answers `null` for the inlined cast and raises
/// `ClassCastException` for the erased one, so the shared program
/// `CastToNothingAdmitsOnlyNull.kt` asks only about checked casts.
const UNCHECKED_NOTHING_CASTS: &str = r#"
inline fun <T> inlined(value: Any?): T = value as T

fun <T> erased(value: Any?): T = value as T

fun box(): String {
    val one: Any? = 1
    val kept: Any? = inlined<Nothing?>(one)
    val passed: Any? = erased<Nothing?>(one)
    val refused: Any? = one as? Nothing
    return if (kept == 1 && passed == 1 && refused == null) "OK" else "$kept $passed $refused"
}
"#;

#[test]
fn an_unchecked_cast_to_nothing_passes_the_value() {
    expect_box_ok_with_stdlib(UNCHECKED_NOTHING_CASTS, "UncheckedNothingCasts");
    expect_native_box(UNCHECKED_NOTHING_CASTS, "UncheckedNothingCasts", "OK");
}

#[test]
fn not_null_assertions_call_no_helper() {
    expect_box_ok_with_stdlib(TWO_ASSERTIONS, "TwoAssertions");
    expect_native_box(TWO_ASSERTIONS, "TwoAssertions", "OK");
    let Some(object) = native_object(TWO_ASSERTIONS, "TwoAssertions") else {
        return;
    };
    assert_eq!(runtime_relocations(&object, &["kt_not_null"]), 0);
    assert_eq!(runtime_relocations(&object, &["kt_null_receiver"]), 1);
}
