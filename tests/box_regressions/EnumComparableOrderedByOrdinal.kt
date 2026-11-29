enum class E { A, B { override fun toString() = "b" }, C }

fun <T : Comparable<T>> smaller(a: T, b: T): T = if (a.compareTo(b) < 0) a else b

fun box(): String {
    if (smaller(E.A, E.B) != E.A) return "fail smaller"
    if (smaller(E.C, E.B) != E.B) return "fail entry body"
    val any: Any = E.B
    if (any !is Comparable<*>) return "fail is"
    val c: Comparable<E> = E.C
    if (c.compareTo(E.A) <= 0) return "fail interface"
    return "OK"
}
