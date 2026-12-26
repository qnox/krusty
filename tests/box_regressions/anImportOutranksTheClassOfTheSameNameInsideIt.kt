// An explicit import outranks the package's own classifier, also inside that classifier: here the
// inferred type of `delegate` is the imported `Q`. A nested class still outranks an import, and a
// type alias of the enclosing class keeps the arguments it fixes.
// FILE: lib.kt
package lib

class Q {
    fun answer(): String = "O"
}

class N {
    fun answer(): String = "imported"
}

// FILE: main.kt
package app

import lib.Q
import lib.N

class Q {
    val delegate = Q()

    fun run(): String = delegate.answer()
}

class Holder {
    class N {
        fun answer(): String = "K"
    }

    val made = N()

    fun run(): String = made.answer()
}

class Box<T>(val v: T?) {
    companion object {
        val empty = StrBox(null)
    }
}

typealias StrBox = Box<String>

fun box(): String {
    val s: String? = Box.empty.v
    return s ?: (makeOwn().run() + Holder().run())
}

// FILE: own.kt
package app

fun makeOwn() = Q()
