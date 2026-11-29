enum class E { A, B, C }

fun <T : Comparable<T>> cmp(a: T, b: T): Int = a.compareTo(b)

fun box(): String {
    if (E.A.compareTo(E.C) >= 0) return "fail direct"
    if (cmp(E.C, E.A) <= 0) return "fail generic"
    if (cmp(E.B, E.B) != 0) return "fail equal"
    return "OK"
}
