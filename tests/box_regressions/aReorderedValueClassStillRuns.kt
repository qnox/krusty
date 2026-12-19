OPTIONAL_JVM_INLINE_ANNOTATION value class S(val s: String) {
    init { require(s.isNotEmpty()) }
    constructor(i: Int) : this(i.toString())
    val len: Int get() = s.length
    companion object { fun of(x: String) = S(x) }
}
fun box(): String {
    val boxed: Any = S(12)
    if (boxed != S.of("12") || boxed.hashCode() != "12".hashCode()) return "FAIL " + boxed
    return if ((boxed as S).len == 2 && boxed.toString() == "S(s=12)") "OK" else "FAIL " + boxed
}
