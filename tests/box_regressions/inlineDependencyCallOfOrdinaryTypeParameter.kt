// WITH_STDLIB
// A dependency call inside an inline function names the function's own type parameter. Expanding
// the call with an argument must leave the dependency's type argument the argument too.
inline fun <T> pair(first: T, second: T): List<T> {
    val a = first
    val b = second
    return listOf(a, b)
}

fun ints(): List<Int> = pair<Int>(1, 2)

fun box(): String = if (ints().toString() == "[1, 2]") "OK" else "FAIL"
