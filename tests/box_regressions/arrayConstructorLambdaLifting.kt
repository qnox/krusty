interface IntHolder {
    fun value(): Int
}

fun invoke(f: () -> Int): Int = f()

fun afterArrayConstructor(): Int {
    val a = Array(3) { it + 1 }
    val first = { a[0] }
    val second = { a[1] }
    return invoke(first) + invoke(second)
}

fun nestedNonInlineInInitializer(): Int {
    val counts = IntArray(3)
    val callbacks = Array(3) { { ++counts[0] } }
    return callbacks[0]() + callbacks[1]() + callbacks[2]() + counts[0]
}

fun mixedPrimitiveAndReference(): Int {
    val p = IntArray(2) { it + 1 }
    val r = Array(2) { it + 10 }
    val after = { p[1] + r[0] }
    return invoke(after)
}

fun insideEnclosingLambda(): Int {
    val outer = {
        val a = Array(2) { it + 5 }
        val inner = { a[0] }
        invoke(inner)
    }
    val sibling = { 7 }
    return invoke(outer) + invoke(sibling)
}

fun anonymousFunctionInitializer(): Int {
    val a = Array(2, fun(i: Int): Int = i + 3)
    val after = { a[1] }
    return invoke(after)
}

fun anonymousObjectInInitializer(): Int {
    val base = 10
    val holders = Array(2) { object : IntHolder { override fun value(): Int = base } }
    val other = object : IntHolder { override fun value(): Int = 4 }
    val after = { holders[0].value() + holders[1].value() + other.value() }
    return invoke(after)
}

fun box(): String {
    if (afterArrayConstructor() != 3) return "fail afterArrayConstructor"
    if (nestedNonInlineInInitializer() != 9) return "fail nestedNonInlineInInitializer"
    if (mixedPrimitiveAndReference() != 12) return "fail mixedPrimitiveAndReference"
    if (insideEnclosingLambda() != 12) return "fail insideEnclosingLambda"
    if (anonymousFunctionInitializer() != 4) return "fail anonymousFunctionInitializer"
    if (anonymousObjectInInitializer() != 24) return "fail anonymousObjectInInitializer"
    return "OK"
}
