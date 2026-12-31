// The lambda parameter of a library inline function takes an element of the wrong class. The JVM
// and Kotlin/Native throw a catchable ClassCastException; kotlinc-wasm reads the element without
// asking and traps with `illegal cast`. This one reads a class.
@Suppress("UNCHECKED_CAST")
fun <T> polluted(value: Any?): List<T> = arrayListOf<Any?>(value) as List<T>

class Node(val n: Int)

fun box(): String =
    try {
        polluted<Node>("a").map { it.n }
        "no exception"
    } catch (e: ClassCastException) {
        "OK"
    }
