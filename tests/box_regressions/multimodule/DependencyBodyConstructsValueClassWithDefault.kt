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

// This class's only use in the library is the omitted-argument construction.
OPTIONAL_JVM_INLINE_ANNOTATION
internal value class Tag(private val name: String = "none") {
    fun label(): String = name
}

fun defaultTag(): String = Tag().label()

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    if (!freshIsEmpty()) return "fail fresh"
    if (grownIsEmpty()) return "fail grown"
    if (defaultTag() != "none") return "fail default tag"
    return "OK"
}
