@file:OptIn(ExperimentalUnsignedTypes::class)
fun nullable(vararg us: UInt?): Int = us.size
fun callNullable(): Int = nullable(1u, null, 2u, null)
fun uint(vararg us: UInt): UInt = us.sum()
fun callSpread(xs: UIntArray): UInt = uint(*xs)
fun callMixed(xs: UIntArray): UInt = uint(4u, *xs, 5u)
fun box(): String {
    if (callNullable() != 4) return "Fail nullable"
    val xs = uintArrayOf(1u, 2u, 3u)
    if (callSpread(xs) != 6u) return "Fail spread"
    if (callMixed(xs) != 15u) return "Fail mixed"
    if (xs !is UIntArray) return "Fail is"
    return "OK"
}
