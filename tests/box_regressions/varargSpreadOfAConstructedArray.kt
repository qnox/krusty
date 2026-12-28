// WITH_STDLIB

fun same(vararg values: Any?): Array<out Any?> = values

fun ints(vararg values: Int): Int = values.sum()

fun box(): String {
    val stored = arrayOf<Any?>("a")
    if (same(*stored) === stored) return "fail stored array"
    if (same(*emptyArray<Any?>()).size != 0) return "fail emptyArray"
    if (same(*arrayOf<Any?>()).size != 0) return "fail arrayOf"
    if (same(*arrayOfNulls<Any>(2)).size != 2) return "fail arrayOfNulls"
    if (same(*Array<Any?>(3) { it })[2] != 2) return "fail Array"
    if (ints(*IntArray(3) { it + 1 }) != 6) return "fail IntArray"
    if (ints(*IntArray(2)) != 0) return "fail IntArray size"
    return "OK"
}
