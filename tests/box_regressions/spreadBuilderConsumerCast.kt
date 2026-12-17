// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tag(val raw: Int)

private fun <T> erased(vararg xs: T): Int = xs.size

private fun typed(vararg xs: String): Int = xs.size

private fun anyUse(x: Any): Int = if (x is Array<*>) x.size else 0

private fun exercise(a: Array<String>, b: Array<String>, tags: Array<Tag>): Int {
    val r1 = erased("x", *a, *b)
    val r2 = typed("x", *a, *b)
    val r3 = anyUse(arrayOf("x", *a, *b))
    val r4 = arrayOf("x", *a, *b).size
    val r5: Array<String> = arrayOf("x", *a, *b)
    val r6 = arrayOf<Any>(*a, *b).size
    val r7 = erased(Tag(1), *tags)
    return r1 + r2 + r3 + r4 + r5.size + r6 + r7
}

fun box(): String {
    val total = exercise(arrayOf("a"), arrayOf("b", "c"), arrayOf(Tag(2), Tag(3)))
    return if (total == 4 + 4 + 4 + 4 + 4 + 3 + 3) "OK" else "fail $total"
}
