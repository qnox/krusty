enum class E { A, B }

class Box(val value: Int) : Comparable<Box> {
    override fun compareTo(other: Box): Int = value - other.value
}

fun <T : Comparable<T>> smaller(a: T, b: T): T = if (a.compareTo(b) < 0) a else b

fun box(): String {
    if (smaller(E.B, E.A) != E.A) return "fail enum"
    if (smaller(Box(2), Box(1)).value != 1) return "fail class"
    return "OK"
}
