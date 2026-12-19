class Step(val n: Int) {
    override fun equals(other: Any?) = other is Step && other.n == n + 1
    override fun hashCode() = 0
}
OPTIONAL_JVM_INLINE_ANNOTATION value class G<T>(val v: T)
OPTIONAL_JVM_INLINE_ANNOTATION value class Small(val v: Short)
fun box(): String {
    val one: Any = G(Step(1))
    val two: Any = G(Step(2))
    if (!one.equals(two)) return "FAIL forward"
    if (two.equals(one)) return "FAIL backward"
    if (Small(7).hashCode() != 7.toShort().hashCode()) return "FAIL hash"
    return if (Small(7) == Small(7)) "OK" else "FAIL small"
}
