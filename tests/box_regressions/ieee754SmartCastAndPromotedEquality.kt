fun eqAnyNullableDouble(a: Any?, b: Any?): Boolean =
    if (a is Double && b is Double) a == b else false

fun eqAnyNonNullDouble(a: Any, b: Any): Boolean =
    if (a is Double && b is Double) a == b else false

fun eqNumberNullableFloat(a: Number?, b: Number?): Boolean =
    if (a is Float && b is Float?) a == b else false

fun eqPromotedNullablePairs(a: Any?, b: Any?, c: Any?, d: Any?): Boolean =
    if (a is Double? && b is Int? && c is Long? && d is Float?) {
        a == b && c == a && d == b && (a == d)
    } else {
        false
    }

fun eqSmartCastMixed(a: Any?, b: Any?): Boolean =
    if (a is Double && b is Int) a == b else false

fun whenAnyNullable(x: Any?): Int =
    when (x) {
        !is Double -> -1
        0.0 -> 1
        else -> 2
    }

fun whenAnyNonNull(x: Any): Int =
    when (x) {
        !is Float -> -1
        0.0F -> 1
        else -> 2
    }

fun box(): String {
    if (!eqAnyNullableDouble(-0.0, 0.0)) return "fail 1"
    if (eqAnyNullableDouble(Double.NaN, Double.NaN)) return "fail 2"
    if (!eqAnyNonNullDouble(-0.0, 0.0)) return "fail 3"
    if (!eqNumberNullableFloat(-0.0F, 0.0F)) return "fail 4"
    if (!eqNumberNullableFloat(-0.0F, null).not()) return "fail 5"
    if (!eqPromotedNullablePairs(-0.0, 0, 0L, -0.0F)) return "fail 6"
    if (!eqPromotedNullablePairs(null, null, null, null)) return "fail 7"
    if (eqPromotedNullablePairs(null, 0, 0L, 0.0F)) return "fail 8"
    if (!eqSmartCastMixed(-0.0, 0)) return "fail 9"
    if (whenAnyNullable(-0.0) != 1) return "fail 10"
    if (whenAnyNullable(null) != -1) return "fail 11"
    if (whenAnyNonNull(-0.0F) != 1) return "fail 12"
    return "OK"
}
