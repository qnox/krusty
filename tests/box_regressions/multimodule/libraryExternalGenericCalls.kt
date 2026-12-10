// A library's bodies call generic functions of the standard library: the call names the type
// arguments it binds, whether inferred from the arguments, from the receiver or written out. A
// program linked against the library's KLIB runs each body as the library wrote it.
// MODULE: lib
// FILE: Library.kt
package fixture

fun numbers(): List<Int> = listOf(3, 1, 2)

fun firstNumber(): Int = numbers().first()

fun names(): List<String> = listOf("a", "b")

fun nothing(): Int = emptyList<String>().size

fun pairOf(left: String, right: Int): Pair<String, Int> = left to right

fun required(value: String?): String = requireNotNull(value)

fun <T : Any> present(value: T?): T = requireNotNull(value)

fun checked(value: Int?): Int = checkNotNull(value)

fun lookup(index: Int): String? = names().getOrNull(index)

fun unique(): Int = setOf(1, 1, 2).size

class Holder(private val items: List<String>) {
    fun second(): String = items.elementAt(1)
}

fun holder(): Holder = Holder(listOf("x", "y"))

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (numbers() != listOf(3, 1, 2)) return "numbers"
    if (firstNumber() != 3) return "first"
    if (names().size != 2) return "names"
    if (nothing() != 0) return "nothing"
    if (pairOf("k", 1) != Pair("k", 1)) return "pair"
    if (required("v") != "v") return "required"
    if (present<String>("q") != "q" || present(1) != 1) return "present"
    if (checked(7) != 7) return "checked"
    if (lookup(1) != "b" || lookup(5) != null) return "lookup"
    if (unique() != 2) return "unique"
    if (holder().second() != "y") return "second"
    return "OK"
}
