// A value the JVM holds as a reference is dropped as one: an assertion, a cast or an array read
// that nothing consumes does not unbox it.
fun <T> id(t: T): T = t

fun asserted() { id(1)!! }
fun cast() { id(1) as Int }
fun castToAny() { id(1) as Any }
fun element() { arrayOf(1)[0] }
fun primitiveElement(chars: CharArray) { chars[0] }
fun longElement(longs: Array<Long>) { longs[0] }
fun parameter(x: Any) { x as Long }
fun returned(): Any = id(1) as Any
fun unboxed(): Int = arrayOf(1)[0]

fun box(): String {
    asserted()
    cast()
    castToAny()
    element()
    primitiveElement(charArrayOf('a'))
    longElement(arrayOf(1L))
    parameter(1L)
    if (returned() != 1) return "fail returned"
    if (unboxed() != 1) return "fail unboxed"
    return "OK"
}
