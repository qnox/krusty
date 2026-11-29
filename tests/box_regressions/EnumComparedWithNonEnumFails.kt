enum class E { A, B }

fun box(): String {
    @Suppress("UNCHECKED_CAST")
    val a = E.A as Comparable<Any>
    return try {
        a.compareTo(Any())
        "fail: no exception"
    } catch (e: ClassCastException) {
        "OK"
    }
}
