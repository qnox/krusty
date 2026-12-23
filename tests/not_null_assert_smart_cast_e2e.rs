//! PLATFORM: JVM kotlinc's `CHECK_NOT_NULL` (`operand!!`) runs on the un-smart-casted operand
//! before applying any smart-cast unboxing or cast conversion.

use super::common;

const SOURCE: &str = r#"
@JvmInline
value class V(val x: Int)

@JvmInline
value class Id(val s: String)

open class Base(val v: Int)
class Sub(v: Int) : Base(v)

fun nullableIntWhen(p: Int?): Int = when (p) {
    null -> 3
    else -> p!!
}

fun nullableAnyToIntWhen(p: Any?): Int = when (p) {
    !is Int -> 3
    else -> p!!
}

fun nullableAnyToStringWhen(p: Any?): String = when (p) {
    !is String -> ""
    else -> p!!
}

fun nullableStringSmartCastWhen(p: Any?): String = when (p) {
    !is String? -> ""
    else -> p!!
}

fun nullableIntSmartCastWhen(p: Any?): Int = when (p) {
    !is Int? -> 0
    else -> p!!
}

fun ifNotNull(p: Int?): Int = if (p != null) p!! else 3

fun nonNullAny(p: Any): Int = when (p) {
    !is Int -> 0
    else -> p!!
}

fun plainInt(p: Int): Int = p!!

fun explicitIntCast(p: Int?): Int = (p as Int)!!

fun smartCastToAny(p: Int?): Any = when (p) {
    null -> ""
    else -> p!!
}

fun valueClassWhen(p: V?): V = when (p) {
    null -> V(0)
    else -> p!!
}

fun nullableValueClassSmartCast(p: Any?): V = when (p) {
    !is V? -> V(0)
    else -> p!!
}

fun bothBoxedValueClass(b: Boolean, p: V?, q: V?): V = when (b) {
    true -> p!!
    false -> q!!
}

fun mixedLocalValueClass(p: V?): Int {
    val w = when (p) {
        null -> V(0)
        else -> p!!
    }
    return w.x
}

fun viaSafeLet(s: String?): Id? = s?.let { Id(it) }

fun capturedBaseAsSub(): Sub {
    var x: Base? = null
    val setter = { x = Sub(21) }
    setter()
    if (x !is Sub) throw AssertionError()
    return x!!
}

fun capturedNullableInt(): Int {
    var x: Int? = null
    val setter = { x = 22 }
    setter()
    if (x == null) throw AssertionError()
    return x!!
}

fun box(): String {
    if (nullableIntWhen(null) != 3 || nullableIntWhen(7) != 7) return "FAIL 1"
    if (nullableAnyToIntWhen("x") != 3 || nullableAnyToIntWhen(7) != 7) return "FAIL 2"
    if (nullableAnyToStringWhen(1) != "" || nullableAnyToStringWhen("a") != "a") return "FAIL 3"
    if (nullableStringSmartCastWhen(1) != "" || nullableStringSmartCastWhen("b") != "b") {
        return "FAIL 4"
    }
    if (nullableIntSmartCastWhen("x") != 0 || nullableIntSmartCastWhen(8) != 8) return "FAIL 5"
    if (ifNotNull(null) != 3 || ifNotNull(9) != 9) return "FAIL 6"
    if (nonNullAny("x") != 0 || nonNullAny(5) != 5) return "FAIL 7"
    if (plainInt(4) != 4) return "FAIL 8"
    if (explicitIntCast(6) != 6) return "FAIL 9"
    if (smartCastToAny(null) != "" || smartCastToAny(2) != 2) return "FAIL 10"
    if (valueClassWhen(null).x != 0 || valueClassWhen(V(11)).x != 11) return "FAIL 11"
    if (nullableValueClassSmartCast("x").x != 0 || nullableValueClassSmartCast(V(12)).x != 12) {
        return "FAIL 12"
    }
    if (bothBoxedValueClass(true, V(13), V(14)).x != 13 || bothBoxedValueClass(false, V(13), V(14)).x != 14) {
        return "FAIL 13"
    }
    if (mixedLocalValueClass(null) != 0 || mixedLocalValueClass(V(15)) != 15) return "FAIL 14"
    if (viaSafeLet(null) != null || viaSafeLet("ok")?.s != "ok") return "FAIL 15"
    if (capturedBaseAsSub().v != 21) return "FAIL 16"
    if (capturedNullableInt() != 22) return "FAIL 17"
    return "OK"
}
"#;

#[test]
fn not_null_assert_smart_cast_matches_every_class_artifact() {
    let classes = common::classes_against_kotlinc_module(&[("NotNullAssertSmartCast.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn not_null_assert_smart_cast_keeps_its_behavior() {
    common::expect_box_same_as_kotlinc(SOURCE, "NotNullAssertSmartCast");
}
