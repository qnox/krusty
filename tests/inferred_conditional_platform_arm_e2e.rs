//! A conditional no expected type reaches is typed by its arms, and kotlinc coerces each arm to that
//! type in fir2ir. One led by a non-null arm is non-null, so every Java arm is checked where it
//! produces its value and named for its producer. One led by a Java arm stays flexible and its
//! value is checked once after the join, with no name. A `try` checks its arms the same way, but
//! without a name, and an elvis commits its right side. A declared type still reaches each arm.
use super::common;

const SOURCE: &str = r#"import java.util.UUID

fun take(s: String) = s

fun nonNullFirst(c: Boolean): Int {
    val s = if (c) "a" else UUID.randomUUID().toString()
    return s.length
}

fun nonNullFirstVariable(c: Boolean, t: String): Int {
    val s = if (c) t else UUID.randomUUID().toString()
    return s.length
}

fun platformFirst(c: Boolean): Int {
    val s = if (c) UUID.randomUUID().toString() else "b"
    return s.length
}

fun bothPlatform(c: Boolean): Int {
    val s = if (c) UUID.randomUUID().toString() else UUID.randomUUID().toString()
    return s.length
}

fun whenNonNullFirst(c: Boolean): Int {
    val s = when { c -> "a"; else -> UUID.randomUUID().toString() }
    return s.length
}

fun whenPlatformFirst(x: Int): Int {
    val s = when (x) { 1 -> UUID.randomUUID().toString(); else -> "b" }
    return s.length
}

fun whenMiddle(x: Int): Int {
    val s = when (x) { 1 -> "a"; 2 -> UUID.randomUUID().toString(); else -> "b" }
    return s.length
}

fun nestedLast(c: Boolean, d: Boolean): Int {
    val s = if (c) "a" else if (d) "b" else UUID.randomUUID().toString()
    return s.length
}

fun nestedMiddle(c: Boolean, d: Boolean): Int {
    val s = if (c) "a" else if (d) UUID.randomUUID().toString() else "b"
    return s.length
}

fun nestedPlatformFirst(c: Boolean, d: Boolean): Int {
    val s = if (c) UUID.randomUUID().toString() else if (d) "b" else "c"
    return s.length
}

fun tryNonNullFirst(): Int {
    val s = try { "a" } catch (e: Exception) { UUID.randomUUID().toString() }
    return s.length
}

fun tryPlatformFirst(): Int {
    val s = try { UUID.randomUUID().toString() } catch (e: Exception) { "a" }
    return s.length
}

fun tryBothPlatform(): Int {
    val s = try { UUID.randomUUID().toString() } catch (e: Exception) { UUID.randomUUID().toString() }
    return s.length
}

fun elvisRight(a: String?): Int {
    val s = a ?: UUID.randomUUID().toString()
    return s.length
}

fun elvisPlatformLeft(): Int {
    val s = UUID.randomUUID().toString() ?: "x"
    return s.length
}

fun nullableArm(c: Boolean): Int {
    val s = if (c) null else UUID.randomUUID().toString()
    return s?.length ?: 0
}

fun asArgument(c: Boolean) = take(if (c) "a" else UUID.randomUUID().toString())

fun asArgumentPlatformFirst(c: Boolean) = take(if (c) UUID.randomUUID().toString() else "b")

fun elvisAsArgument(a: String?) = take(a ?: UUID.randomUUID().toString())

fun inferredResult(c: Boolean) = if (c) "a" else UUID.randomUUID().toString()

fun inferredResultPlatformFirst(c: Boolean) = if (c) UUID.randomUUID().toString() else "b"

fun inferredResultBothPlatform(c: Boolean) = if (c) UUID.randomUUID().toString() else UUID.randomUUID().toString()

fun declaredResultBothPlatform(c: Boolean): String = if (c) UUID.randomUUID().toString() else UUID.randomUUID().toString()

fun asAny(c: Boolean) = takeAny(if (c) "a" else UUID.randomUUID().toString())

fun takeAny(value: Any) = value

fun declaredAny(c: Boolean): Any {
    val s: Any = if (c) "a" else UUID.randomUUID().toString()
    return s
}

fun declaredResultAny(c: Boolean): Any = if (c) "a" else UUID.randomUUID().toString()

fun receiverLet(c: Boolean) = (if (c) "a" else UUID.randomUUID().toString()).let { it.length }

fun receiverLetPlatformFirst(c: Boolean) = (if (c) UUID.randomUUID().toString() else "a").let { it.length }

fun receiverMemberPlatformFirst(c: Boolean) = (if (c) UUID.randomUUID().toString() else "a").length

fun String.size() = length

fun receiverExtensionPlatformFirst(c: Boolean) = (if (c) UUID.randomUUID().toString() else "a").size()

fun declaredLocal(c: Boolean): Int {
    val s: String = if (c) UUID.randomUUID().toString() else "b"
    return s.length
}

fun box(): String {
    val lengths = nonNullFirst(true) + nonNullFirstVariable(false, "t") + platformFirst(false) +
        bothPlatform(true) + whenNonNullFirst(false) + whenPlatformFirst(1) + whenMiddle(2) +
        nestedLast(false, false) + nestedMiddle(false, true) + nestedPlatformFirst(true, true) +
        tryNonNullFirst() + tryPlatformFirst() + tryBothPlatform() + elvisRight(null) +
        elvisPlatformLeft() + nullableArm(false) + asArgument(false).length +
        asArgumentPlatformFirst(true).length + elvisAsArgument(null).length +
        inferredResult(false).length + inferredResultPlatformFirst(true).length +
        inferredResultBothPlatform(true).length + declaredResultBothPlatform(false).length +
        declaredLocal(true) + asAny(false).toString().length + declaredAny(false).toString().length +
        declaredResultAny(false).toString().length + receiverLet(false) +
        receiverLetPlatformFirst(true) + receiverMemberPlatformFirst(false) +
        receiverExtensionPlatformFirst(true)
    return if (lengths > 0) "OK" else "fail"
}
"#;

#[test]
fn a_java_arm_of_a_conditional_with_no_expected_type_is_checked_like_kotlinc() {
    common::assert_class_code_matches_kotlinc(
        "InferredConditionalPlatformArm",
        SOURCE,
        "InferredConditionalPlatformArmKt",
    );
}

/// The same positions with a Java value no nullness annotation covers. An argument checks it once
/// after the join, where an annotated value is checked at the call that produced it.
const PLAIN: &str = r#"fun take(s: String) = s

fun nonNullFirst(c: Boolean): Int {
    val s = if (c) "a" else System.getenv("KRUSTY_ABSENT_1")
    return s.length
}

fun platformFirst(c: Boolean): Int {
    val s = if (c) System.getenv("KRUSTY_ABSENT_2") else "b"
    return s.length
}

fun bothPlatform(c: Boolean): Int {
    val s = if (c) System.getenv("KRUSTY_ABSENT_3") else System.getenv("KRUSTY_ABSENT_4")
    return s.length
}

fun whenMiddle(x: Int): Int {
    val s = when (x) { 1 -> "a"; 2 -> System.getenv("KRUSTY_ABSENT_5"); else -> "b" }
    return s.length
}

fun tryNonNullFirst(): Int {
    val s = try { "a" } catch (e: Exception) { System.getenv("KRUSTY_ABSENT_6") }
    return s.length
}

fun elvisRight(a: String?): Int {
    val s = a ?: System.getenv("KRUSTY_ABSENT_7")
    return s.length
}

fun asArgument(c: Boolean) = take(if (c) "a" else System.getenv("KRUSTY_ABSENT_8"))

fun elvisAsArgument(a: String?) = take(a ?: System.getenv("KRUSTY_ABSENT_9"))

fun inferredResult(c: Boolean) = if (c) "a" else System.getenv("KRUSTY_ABSENT_10")

fun inferredResultBothPlatform(c: Boolean) =
    if (c) System.getenv("KRUSTY_ABSENT_11") else System.getenv("KRUSTY_ABSENT_12")

fun declaredResultAny(c: Boolean): Any = if (c) "a" else System.getProperty("java.home")

fun box(): String {
    val total = nonNullFirst(true) + platformFirst(false) + whenMiddle(3) + elvisRight("e") +
        asArgument(true).length + elvisAsArgument("e").length + inferredResult(true).length +
        declaredResultAny(false).toString().length
    return if (total > 0) "OK" else "fail"
}
"#;

#[test]
fn a_plain_java_arm_of_a_conditional_with_no_expected_type_is_checked_like_kotlinc() {
    common::assert_class_code_matches_kotlinc(
        "PlainConditionalPlatformArm",
        PLAIN,
        "PlainConditionalPlatformArmKt",
    );
}

const FLEXIBLE_CONSUMER: &str = r#"import java.util.Optional

class Scope<T, B>(val value: T) {
    infix fun returns(v: T): Int = 1
}

class Mock {
    fun <T> every(block: Mock.() -> T): Scope<T, Unit> = Scope(block(this))
}

fun platformLedArgument(m: Mock, s: String?): Int =
    m.every { Optional.ofNullable(s) } returns
        if (s != null) Optional.of(s) else Optional.empty()

fun platformLedReversed(m: Mock, s: String?): Int =
    m.every { Optional.ofNullable(s) } returns
        if (s == null) Optional.empty() else Optional.of(s)

fun box(): String {
    val m = Mock()
    return if (platformLedArgument(m, "a") + platformLedReversed(m, null) == 2) "OK" else "fail"
}
"#;

#[test]
fn a_java_led_conditional_passed_to_a_type_variable_parameter_is_not_checked_like_kotlinc() {
    common::assert_class_code_matches_kotlinc(
        "FlexibleConsumerConditional",
        FLEXIBLE_CONSUMER,
        "FlexibleConsumerConditionalKt",
    );
}
