// FILE: Declaration.kt
fun <T> Array<T>.keep(predicate: (T) -> Boolean): List<T> = filter(predicate)

fun call(f: () -> String) = f()

inline fun <reified T> instancesOf(values: Array<Any>): List<T> =
    values.keep { it is T }.map { it as T }

inline fun exclaim(s: String): String = call { s + "!" }
// FILE: Caller.kt
fun box(): String {
    val values: Array<Any> = arrayOf("O", 1, 2L)
    if (instancesOf<Int>(values) != listOf(1)) return "ints"
    val strings = instancesOf<String>(values)
    if (exclaim("K") != "K!") return "exclaim"
    return strings[0] + "K"
}
