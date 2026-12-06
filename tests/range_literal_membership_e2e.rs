//! Membership in a range literal is compiled like kotlinc's `RangeContainsLowering`: `x in a..b`
//! is `a <= x && x <= b` in the widest numeric type of the three, with a temporary only for an
//! operand that may have side effects, and a constant inclusive upper bound made exclusive. A
//! plain value read keeps kotlinc's comparison order: a failed lower comparison may skip an
//! effectful upper bound, and a mutable local is read before the upper expression. A `downTo`
//! progression and a user `contains` extension are called.

use super::common;

const FUNCTIONS: &str = r#"
var log = ""

fun next(value: Int): Int {
    log += value
    return value
}

fun nextLong(value: Long): Long {
    log += value
    return value
}

operator fun IntRange.contains(value: Short): Boolean = value.toInt() == 7
operator fun IntRange.contains(value: Byte): Boolean = value.toInt() == 1

fun sameType(x: Int) = x in 1..10
fun sameTypeLong(x: Long) = x in 1L..10L
fun maxBound(x: Int) = x in 1..Int.MAX_VALUE
fun until(x: Int) = x in 1 until 10
fun openEnd(x: Int, end: Int) = x in 1..<end
fun character(c: Char) = c in 'a'..'z'
fun floating(x: Double) = x in 1.0..2.0
fun notIn(x: Int) = x !in 1..10
fun notInFloating(x: Double) = x !in 1.0..2.0
fun longValue(x: Long) = x in 1..10
fun byteValue(x: Byte) = x in 1..10
fun byteBounds(x: Int, a: Byte, b: Byte) = x in a..b
fun floatValue(x: Float) = x in 1.0..2.0
fun longBounds(x: Int) = x in 1L..nextLong(10L)
fun constantValue() = 5 in next(1)..10
fun upperEffect(x: Int) = x in 1..next(10)
fun mutableValueReadPrecedesUpper(initial: Int): Boolean {
    var value = initial
    return value in 1..when {
        else -> {
            value = 5
            3
        }
    }
}
fun lowerEffect(x: Int) = x in next(1)..10
fun bothEffects(x: Int) = x in next(1)..next(10)
fun valueEffect() = next(5) in next(1)..next(10)
fun valueEffectConstantBounds() = next(5) in 1..10
fun downTo(x: Int) = x in 10 downTo 1
fun userExtension(x: Short) = x in 1..10
fun uniformByte(value: Byte, start: Byte, end: Byte) = value in start..end
fun uniformShort(value: Short, start: Short, end: Short) = value in start..end
"#;

const BOX: &str = r#"fun box(): String {
    val results = listOf(
        sameType(10), sameTypeLong(11L), maxBound(Int.MAX_VALUE), until(10), openEnd(4, 5),
        character('q'), floating(2.0), notIn(0), notInFloating(Double.NaN), longValue(10L),
        byteValue(1), byteBounds(3, 2, 4), floatValue(1.5f), longBounds(10), constantValue(),
        upperEffect(3), upperEffect(0), mutableValueReadPrecedesUpper(2), lowerEffect(3),
        bothEffects(3), valueEffect(), valueEffectConstantBounds(), downTo(10), userExtension(7),
        userExtension(5), uniformByte(2, 1, 3), uniformShort(2, 1, 3),
    )
    return if (results == listOf(
            true, false, true, false, true, true, true, true, true, true, true, true, true, true,
            true, true, false, true, true, true, true, true, true, true, false, false, false,
        ) && log == "10110111011055") "OK" else "$results $log"
}
"#;

#[test]
fn range_literal_membership_is_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "RangeLiteralMembership",
        FUNCTIONS,
        &["RangeLiteralMembershipKt"],
    );
}

#[test]
fn range_literal_membership_runs_like_kotlinc() {
    common::expect_box_same_as_kotlinc(&format!("{FUNCTIONS}{BOX}"), "range_literal_membership");
}

#[test]
fn platform_floating_nan_not_in_negates_the_positive_membership() {
    let java = [(
        "PlatformValue.java".to_string(),
        "public final class PlatformValue {\
            public static Double nan() { return Double.NaN; }\
            public static Float nanFloat() { return Float.NaN; }\
            public static Double absent() { return null; }\
            public static Float absentFloat() { return null; }\
            public static Object absentObject() { return null; }\
            public static Object text() { return \"1\"; }\
            public static Object integer() { return Integer.valueOf(1); }\
        }"
        .to_string(),
    )];
    let (directory, _) = common::javac_compile(&java, &[]).expect("compile Java platform value");
    let source = r#"
fun platformDoubleNotIn(): Boolean = PlatformValue.nan() !in 1.0..2.0
fun platformFloatNotIn(): Boolean = PlatformValue.nanFloat() !in 1.0f..2.0f
fun box(): String = if (platformDoubleNotIn() && platformFloatNotIn()) "OK" else "FAIL"
"#;
    common::assert_class_code_matches_kotlinc_jdk_cp(
        "PlatformFloatingRange",
        source,
        "PlatformFloatingRangeKt",
        std::slice::from_ref(&directory),
    );
    common::expect_true_e2e(
        "platform Float and Double NaN !in floating ranges",
        source,
        std::slice::from_ref(&directory),
    );
    let null_source = r#"
fun absentDoubleThrows(): Boolean = try {
    PlatformValue.absent() !in 1.0..2.0
    false
} catch (_: NullPointerException) {
    true
}
fun absentFloatThrows(): Boolean = try {
    PlatformValue.absentFloat() !in 1.0f..2.0f
    false
} catch (_: NullPointerException) {
    true
}
fun box(): String = if (absentDoubleThrows() && absentFloatThrows()) "OK" else "FAIL"
"#;
    common::expect_true_e2e(
        "platform Float and Double nulls fail their non-null range comparisons",
        null_source,
        std::slice::from_ref(&directory),
    );
    let null_bound_code_source = r#"
fun absentDoubleStart(): Boolean = 1.5 in PlatformValue.absent()..2.0
fun absentDoubleEnd(): Boolean = 1.5 in 1.0..PlatformValue.absent()
fun absentFloatStart(): Boolean = 1.5f in PlatformValue.absentFloat()..2.0f
fun absentFloatEnd(): Boolean = 1.5f in 1.0f..PlatformValue.absentFloat()
"#;
    common::assert_class_code_matches_kotlinc_jdk_cp(
        "PlatformFloatingRangeBounds",
        null_bound_code_source,
        "PlatformFloatingRangeBoundsKt",
        std::slice::from_ref(&directory),
    );
    let null_bound_source = r#"
fun absentDoubleStartThrows(): Boolean = try {
    1.5 in PlatformValue.absent()..2.0
    false
} catch (_: NullPointerException) {
    true
}
fun absentDoubleEndThrows(): Boolean = try {
    1.5 in 1.0..PlatformValue.absent()
    false
} catch (_: NullPointerException) {
    true
}
fun absentFloatStartThrows(): Boolean = try {
    1.5f in PlatformValue.absentFloat()..2.0f
    false
} catch (_: NullPointerException) {
    true
}
fun absentFloatEndThrows(): Boolean = try {
    1.5f in 1.0f..PlatformValue.absentFloat()
    false
} catch (_: NullPointerException) {
    true
}
fun box(): String = if (
    absentDoubleStartThrows() && absentDoubleEndThrows() &&
    absentFloatStartThrows() && absentFloatEndThrows()
) "OK" else "FAIL"
"#;
    common::expect_true_e2e(
        "platform Float and Double null bounds fail their range comparisons",
        null_bound_source,
        std::slice::from_ref(&directory),
    );
    let widened_platform_source = r#"
fun nullIn(): Boolean = PlatformValue.absentObject() in 1..2
fun textIn(): Boolean = PlatformValue.text() in 1..2
fun integerIn(): Boolean = PlatformValue.integer() in 1..2
fun nullNotIn(): Boolean = PlatformValue.absentObject() !in 1..2
fun textNotIn(): Boolean = PlatformValue.text() !in 1..2
fun integerNotIn(): Boolean = PlatformValue.integer() !in 1..2
fun box(): String = if (
    !nullIn() && !textIn() && integerIn() &&
    nullNotIn() && textNotIn() && !integerNotIn()
) "OK" else "FAIL"
"#;
    assert_eq!(
        common::kotlinc_box_result_with_classpath(
            widened_platform_source,
            std::slice::from_ref(&directory),
        ),
        "OK",
        "platform widened reference oracle",
    );
    common::expect_true_e2e(
        "platform widened range values preserve boxed instanceof membership",
        widened_platform_source,
        std::slice::from_ref(&directory),
    );
    if let Some(root) = directory.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// A Java value written as the receiver of the floating-point `rangeTo` extension is that
/// extension's receiver argument: kotlinc asserts it like a written `rangeTo` call's receiver,
/// whether the range is kept or only compared against.
#[test]
fn platform_floating_range_start_is_asserted_as_the_extension_receiver() {
    let java = [(
        "PlatformBound.java".to_string(),
        "public final class PlatformBound {\
            public static Double one() { return 1.0; }\
            public static Float oneFloat() { return 1.0f; }\
        }"
        .to_string(),
    )];
    let (directory, _) = common::javac_compile(&java, &[]).expect("compile Java platform bound");
    let source = r#"
fun doubleRange(): ClosedFloatingPointRange<Double> = PlatformBound.one()..2.0
fun floatRange(): ClosedFloatingPointRange<Float> = PlatformBound.oneFloat()..2.0f
fun calledRange(): ClosedFloatingPointRange<Double> = PlatformBound.one().rangeTo(2.0)
fun box(): String = if (1.5 in doubleRange() && 1.5f in floatRange() && 1.5 in calledRange()) "OK" else "FAIL"
"#;
    common::assert_class_code_matches_kotlinc_jdk_cp(
        "PlatformFloatingRangeStart",
        source,
        "PlatformFloatingRangeStartKt",
        std::slice::from_ref(&directory),
    );
    common::expect_true_e2e(
        "platform floating range starts",
        source,
        std::slice::from_ref(&directory),
    );
    if let Some(root) = directory.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn only_the_in_operator_compares_with_a_range_literal_s_bounds() {
    common::assert_classes_identical_to_kotlinc(
        "RangeMembershipOperatorForm",
        include_str!("box_regressions/rangeMembershipOperatorForm.kt"),
        &["RangeMembershipOperatorFormKt"],
    );
}
