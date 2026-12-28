//! Native passes a cast or an `is` of an object of exactly the named class in the frame, and
//! raises `!!`'s failure from the frame's shared null block. Each program is checked against the
//! JVM first, so the answer is Kotlin's.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};
use super::native_flow_proven_casts_e2e::runtime_relocations;
use super::native_frame_objects_e2e::native_object;

const CASTS: &str = include_str!("box_regressions/CastsOfExactAndOtherClasses.kt");

/// Two `!!` in one frame: one raiser between them, and no call on the path that passes.
const TWO_ASSERTIONS: &str = r#"
fun joined(left: String?, right: String?): String = left!! + right!!

fun box(): String = joined("O", "K")
"#;

#[test]
fn casts_and_checks_answer_as_kotlin_does_for_every_class() {
    expect_box_ok_with_stdlib(CASTS, "ExactAndOtherClasses");
    expect_native_box(CASTS, "ExactAndOtherClasses", "OK");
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
