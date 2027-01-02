// A callable reference rules out the overload whose comparator parameter cannot take it, so
// `compareBy(W::t, W::k)` reaches the `vararg` selectors and not `compareBy(comparator, selector)`.
class W(val t: Int, val k: String) {
    fun cmp(other: W): Int = k.compareTo(other.k)
}

fun <T> pick(vararg selectors: (T) -> Comparable<*>?): String = "selectors"

fun <T, K> pick(comparator: Comparator<in K>, selector: (T) -> K): String = "comparator"

fun box(): String {
    val values = listOf(W(2, "b"), W(1, "z"), W(1, "a"))
    val both = values.sortedWith(compareBy(W::t, W::k)).joinToString("") { it.k }
    if (both != "azb") return "both $both"
    val one = values.sortedWith(compareBy(W::t)).joinToString("") { it.k }
    if (one != "zab") return "one $one"
    val selectors = pick(W::t, W::k)
    if (selectors != "selectors") return "references $selectors"
    val comparator = pick(W::cmp, { w: W -> w })
    if (comparator != "comparator") return "comparator $comparator"
    return "OK"
}
