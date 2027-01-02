fun any(x: UInt, y: Any?): Boolean = x == y

fun anyNe(x: ULong, y: Any): Boolean = x != y

fun byte(x: UByte, y: Any?): Boolean = x == y

fun short(x: UShort, y: Any?): Boolean = x == y

fun rightOnly(x: Any?, y: UInt): Boolean = x == y

fun constant(y: Any?): Boolean = 5u == y

fun make(): UInt = 3u

fun call(y: Any?): Boolean = make() == y

fun comparable(x: UInt, y: Comparable<UInt>): Boolean = x == y

fun whenAny(x: UInt, y: Any?): Int = when (x) {
    y -> 1
    else -> 2
}

val top: UInt = 5u
private val hidden: UInt = 5u
var topLong: ULong = 5UL
val topNullable: UInt? = 5u
val reference: Any = 5u
val longReference: Any = 5UL

fun topLevel(): Boolean =
    top == reference && reference == top && hidden == reference && reference == hidden &&
        topLong == longReference && longReference == topLong &&
        topNullable == reference && reference == topNullable

fun captured(a: Any?): Boolean {
    var u: UInt = 5u
    var n: UByte = 200u
    val touch = {
        u += 0u
        n = n
    }
    touch()
    return a == u && u == a && a != n && n != a
}

fun box(): String {
    if (!topLevel()) return "topLevel"
    if (!captured(5u) || captured(5)) return "captured"
    if (!any(5u, 5u) || any(5u, 5) || any(5u, 5UL) || any(5u, null)) return "any"
    if (anyNe(5UL, 5UL) || !anyNe(5UL, 5L)) return "anyNe"
    if (!byte(200u, 200u.toUByte()) || byte(200u, (-56).toByte())) return "byte"
    if (!short(7u, 7u.toUShort()) || short(7u, 7.toShort())) return "short"
    if (!rightOnly(5u, 5u) || rightOnly(5, 5u)) return "rightOnly"
    if (!constant(5u) || constant(5)) return "constant"
    if (!call(3u) || call(3)) return "call"
    if (!comparable(5u, 5u) || comparable(5u, 6u)) return "comparable"
    if (whenAny(5u, 5u) != 1 || whenAny(5u, 5) != 2) return "whenAny"
    return "OK"
}
