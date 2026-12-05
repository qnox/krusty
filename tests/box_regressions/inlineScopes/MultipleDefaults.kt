package scopes
inline fun inc(x: Int): Int = x + 1
inline fun twice(x: Int): Int = x * 2
inline fun defaulted(a: Int, b: Int = inc(a), c: Int = twice(b)): Int = c
fun output(): Int {
    val first = defaulted(1)
    val second = defaulted(2)
    return first + second
}

fun box(): String = if (output() == 10) "OK" else "unexpected default values"
