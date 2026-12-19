// A later comparison of that operand with an unrelated type is not an incompatible equality.

data class Point(val x: Int)
OPTIONAL_JVM_INLINE_ANNOTATION value class Meters(val amount: Int)
fun box(): String {
    val a: Any = Point(1)
    if (a != Point(1)) return "point"
    if (a == 1) return "point and Int"
    val b: Any = Meters(1)
    if (b != Meters(1)) return "meters"
    if (b == 1) return "meters and Int"
    return "OK"
}
