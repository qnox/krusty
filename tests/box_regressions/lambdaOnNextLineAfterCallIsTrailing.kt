fun check(a: Int, b: Int, f: (Int, Int) -> Boolean): Boolean = f(a, b)

fun branch(x: Int): Boolean = when (x) {
    1 ->
        check(1, 2)
            { p, q -> p > q }
    2 ->
        check(2, 1)
            { p, q -> p > q }
    else -> false
}

fun pick(xs: List<Int>, keep: (Int) -> Boolean): List<Int> = xs.filter(keep)

fun filtered(): List<Int> {
    val kept = ArrayList<Int>()
    for (x in pick(listOf(1, 2, 3))
    { it > 1 })
        kept.add(x)
    return kept
}

@Target(AnnotationTarget.EXPRESSION)
@Retention(AnnotationRetention.SOURCE)
annotation class Mark

fun labelled(): Boolean {
    return check(5, 1)
     l@{ p, q -> if (p > q) return@l true else false }
}

fun annotated(): Boolean {
    return check(5, 1)
     @Mark { p, q -> p > q }
}

fun box(): String {
    val direct = check(3, 1)
    { p, q -> p > q }
    if (!direct) return "fail statement"
    if (branch(1)) return "fail branch 1"
    if (!branch(2)) return "fail branch 2"
    if (filtered() != listOf(2, 3)) return "fail for header: ${filtered()}"
    if (!labelled()) return "fail label"
    if (!annotated()) return "fail annotation"
    return "OK"
}
