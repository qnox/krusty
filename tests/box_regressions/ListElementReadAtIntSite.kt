// WITH_STDLIB

class Evens : AbstractList<Int>() {
    override val size = 4
    override fun get(index: Int): Int = index * 2
}

fun first(xs: List<Int>): Int = xs[0]
fun total(xs: List<Int>): Int { var s = 0; for (i in xs.indices) s += xs[i]; return s }
fun nullable(xs: List<Int?>): Int? = xs[1]

fun box(): String {
    if (total(listOf(1, 2, 3)) != 6) return "FAIL listOf"
    if (total(mutableListOf(4, 5, 6)) != 15) return "FAIL mutable"
    if (total(Evens()) != 12) return "FAIL program list"
    if (total((1..4).toList().subList(1, 3)) != 5) return "FAIL subList"
    if (first(arrayListOf(9)) != 9) return "FAIL arrayList"
    if (nullable(listOf(1, null)) != null) return "FAIL nullable element"
    try {
        first(emptyList())
        return "FAIL no exception"
    } catch (e: IndexOutOfBoundsException) {
    }
    return "OK"
}
