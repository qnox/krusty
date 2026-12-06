// WITH_STDLIB
// MODULE: lib
// FILE: lib.kt
package lib

class Outer(val tag: String) {
    class Leaf(val value: Int) {
        fun doubled(): Int = value * 2
    }

    object Registry {
        fun label(): String = "O"
    }

    companion object {
        fun make(tag: String): Outer = Outer(tag)
        fun leaf(): Leaf = Leaf(21)
    }

    fun tagged(): String = tag + Registry.label()
}

fun leaf(): Outer.Leaf = Outer.Leaf(4)

fun registry(): String = Outer.Registry.label()

fun made(): Outer = Outer.make("M")

fun fromCompanion(): Int = Outer.leaf().doubled()

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String {
    if (leaf().doubled() != 8) return "nested"
    if (fromCompanion() != 42) return "companion"
    if (made().tagged() != "MO") return "outer"
    return registry() + "K"
}
