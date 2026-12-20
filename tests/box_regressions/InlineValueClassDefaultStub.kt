// An inline value-class member whose call omits a default inlines the compiled `-impl$default`
// stub with its mask, as kotlinc does, whether the member is public or private.
OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val x: Int) {
    inline fun plus2(step: Int, scale: Int = 2): Int = x + step * scale

    private inline fun priv(a: Int, b: Int = 5): Int = x * a + b

    fun go(): Int = priv(2) + priv(2, 1)
}

fun a(v: V): Int = v.plus2(1) + v.plus2(1, 3)

fun box(): String {
    val v = V(10)
    if (a(v) != 12 + 13) return "FAIL a"
    if (v.go() != 25 + 21) return "FAIL go"
    return "OK"
}
