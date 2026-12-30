// A reference to a local generic `vararg` function takes the whole array, and its adapter declares
// that array with the reference's type argument, not the function's own type parameter.
fun direct(): Int {
    fun <E> count(vararg xs: E): Int = xs.size
    val f: (Array<String>) -> Int = ::count
    return f(arrayOf("a", "b"))
}

fun nested(): Int {
    fun <E> count(vararg xs: List<E>): Int = xs.size
    val f: (Array<List<String>>) -> Int = ::count
    return f(arrayOf(listOf("a")))
}

fun box(): String {
    if (direct() != 2) return "direct"
    if (nested() != 1) return "nested"
    return "OK"
}
