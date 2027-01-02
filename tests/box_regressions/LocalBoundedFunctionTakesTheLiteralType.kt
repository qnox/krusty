fun relation(b: Byte): Int {
    fun <T : Comparable<T>> local(x: T, y: T): Int = x.compareTo(y)
    fun <T> both(x: T, y: T): Int where T : Comparable<T>, T : Number = x.compareTo(y)
    return local(1, 2L) + local(2L, 1) + local(b, 1) + local(1, b) + local(1u, 2uL) + both(1, 2L)
}

fun box(): String = if (relation(1) == -2) "OK" else "wrong ${relation(1)}"
