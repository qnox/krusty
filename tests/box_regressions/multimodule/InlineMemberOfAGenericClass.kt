// MODULE: lib
// FILE: Library.kt
package fixtures

class Slot<E>(val value: E) {
    inline fun read(): E = value

    inline fun <R> transform(block: (E) -> R): R = block(value)
}

class Maybe<E : Any>(val value: E?) {
    inline fun orElse(other: E): E = value ?: other
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.Maybe
import fixtures.Slot

fun box(): String {
    val text = Slot("O").read()
    val length = Slot("abc").transform { it.length }
    val fallback = Maybe<String>(null).orElse("K")
    if (length != 3) return "Fail length: $length"
    return text + fallback
}
