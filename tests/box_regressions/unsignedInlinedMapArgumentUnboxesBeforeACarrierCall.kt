// `map` obtains each element from `Iterator.next()` as a boxed `kotlin/UInt`. An inlined lambda
// that passes that element to a carrier parameter (`testUInt(it)`) unboxes through
// `UInt.unbox-impl` before the call. Leaving the box on the stack fails verification.

const val M1: UInt = 2147483648u
const val M2: ULong = 9223372036854775808UL
fun testUInt(x: UInt) = when (x) {
0u -> "none"
1u -> "one"
M1 -> "M1"
else -> "many"
}
fun testULong(x: ULong) = when (x) {
0UL -> "none"
1UL -> "one"
M2 -> "M2"
else -> "many"
}
fun box(): String {
val t1 = listOf(0u, 1u, 4u, M1).map { testUInt(it) }
if (t1 != listOf("none", "one", "many", "M1")) return "UInt"
val t2 = listOf(0UL, 1UL, 4UL, M2).map { testULong(it) }
if (t2 != listOf("none", "one", "many", "M2")) return "ULong"
return "OK"
}
