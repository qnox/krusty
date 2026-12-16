// MODULE: lib
// FILE: Library.kt
package fixtures

OPTIONAL_JVM_INLINE_ANNOTATION
internal value class Pending<E>(private val holder: Any? = null) {
    fun isEmpty(): Boolean = holder == null

    operator fun plus(element: E): Pending<E> = Pending(element)
}

fun freshIsEmpty(): Boolean = Pending<String>().isEmpty()

fun grownIsEmpty(): Boolean = (Pending<String>() + "x").isEmpty()

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    if (!freshIsEmpty()) return "fail fresh"
    if (grownIsEmpty()) return "fail grown"
    return "OK"
}
