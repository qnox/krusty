class P(val name: String, val xs: Set<Int>) {
    internal fun merged(other: P): List<Int> = (xs + other.xs).sortedBy { it }

    private fun own(): List<Int> = xs.sortedBy { -it }

    fun both(): List<Int> = own() + xs.sortedByDescending { it }
}

fun box(): String {
    val merged = P("a", setOf(2, 1)).merged(P("b", setOf(3)))
    return if (merged == listOf(1, 2, 3)) "OK" else "FAIL: $merged"
}
