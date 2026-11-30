// `==` takes its operands as the `Any?` arguments of `equals`, at the types they had before smart
// casts, unless both are numbers whose smart-cast types convert to their promoted comparison type
// or compare by IEEE 754 as `Float` or `Double`.
fun afterEquality(n: Int?, m: Int): Boolean {
    if (n == m) return n == 8
    return false
}

fun afterIsCheck(n: Any?): Boolean {
    if (n is Int) return n == 8
    return false
}

fun nanAfterIsCheck(x: Any): Boolean {
    if (x is Double) return x == x
    return true
}

fun zeroesAfterIsCheck(x: Any, y: Any): Boolean {
    if (x is Double && y is Float) return x == y
    return false
}

fun widenedAfterIsChecks(x: Any, y: Any): Boolean {
    if (x is Int && y is Long) return x == y
    return false
}

fun sameTypesAfterIsChecks(x: Any, y: Any): Boolean {
    if (x is Int && y is Int) return x == y
    return false
}

fun bytesAfterIsChecks(x: Any, y: Any): Boolean {
    if (x is Byte && y is Byte) return x == y
    return false
}

fun charsAfterIsChecks(x: Any, y: Any): Boolean {
    if (x is Char && y is Char) return x == y
    return false
}

open class Base {
    fun value(): Double? = Double.NaN
}

class Derived : Base()

fun nanFromInheritedCall(x: Base): Boolean {
    if (x is Derived) return x.value() == x.value()
    return true
}

val topLevelAny: Any? = 8
val topLevelInt: Int? = 8

fun topLevelAfterIsCheck(): Boolean {
    if (topLevelAny is Int) return topLevelAny == 8
    return false
}

fun topLevelAfterNullCheck(): Boolean {
    if (topLevelInt != null) return topLevelInt == 8
    return false
}

fun box(): String {
    if (!afterEquality(8, 8) || afterEquality(3, 3) || afterEquality(null, 8)) return "FAIL equality"
    if (!afterIsCheck(8) || afterIsCheck(9) || afterIsCheck("8")) return "FAIL is check"
    if (nanAfterIsCheck(Double.NaN)) return "FAIL NaN"
    if (!zeroesAfterIsCheck(0.0, -0.0f)) return "FAIL zeroes"
    if (!widenedAfterIsChecks(1, 1L)) return "FAIL widened"
    if (!sameTypesAfterIsChecks(1, 1) || sameTypesAfterIsChecks(1, 2)) return "FAIL same types"
    if (!bytesAfterIsChecks(1.toByte(), 1.toByte())) return "FAIL bytes"
    if (!charsAfterIsChecks('c', 'c') || charsAfterIsChecks('c', 'd')) return "FAIL chars"
    if (nanFromInheritedCall(Derived())) return "FAIL inherited call"
    if (!topLevelAfterIsCheck() || !topLevelAfterNullCheck()) return "FAIL top-level"
    return "OK"
}
