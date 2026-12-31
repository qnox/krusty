// The lambda parameter of a library inline function takes an element of the wrong class. The JVM
// and Kotlin/Native throw a catchable ClassCastException; kotlinc-wasm reads the element without
// asking and traps with `illegal cast`.
@Suppress("UNCHECKED_CAST")
fun <T> polluted(value: Any?): List<T> = arrayListOf<Any?>(value) as List<T>

fun box(): String =
    try {
        polluted<Int>("a").map { it }
        "no exception"
    } catch (e: ClassCastException) {
        "OK"
    }
