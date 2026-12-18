fun takeCs(c: CharSequence) = c.length

fun outer(): Int {
    fun <T> inner(x: T): Int where T : Comparable<T>, T : CharSequence = takeCs(x)
    return inner("OK")
}

fun box(): String = if (outer() == 2) "OK" else "local bounds"
