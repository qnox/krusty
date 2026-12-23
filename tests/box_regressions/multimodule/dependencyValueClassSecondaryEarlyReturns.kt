// MODULE: lib
// FILE: Lib.kt
package fixture.secondaryreturn

class Carrier(val value: Int)

private var effects = ""

private fun make(mark: String, value: Int): Carrier {
    effects += mark
    return Carrier(value)
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Box(val wrapped: Carrier) {
    constructor(direct: Int) : this(make("d", direct)) {
        if (direct == 0) return
        effects += "D"
    }

    constructor(inline: String) : this(make("i", inline.length)) {
        run first@{
            if (inline.length == 1) return@first
            if (inline.isEmpty()) return
            effects += "L"
        }
        effects += "I"
    }

    fun read(): Int = wrapped.value
}

fun direct(value: Int): Int = Box(value).read()
fun inlined(value: String): Int = Box(value).read()
fun observed(): String = effects

// MODULE: main(lib)
// FILE: Main.kt
import fixture.secondaryreturn.direct
import fixture.secondaryreturn.inlined
import fixture.secondaryreturn.observed

fun box(): String {
    if (direct(0) != 0 || observed() != "d") return "direct early: ${observed()}"
    if (direct(4) != 4 || observed() != "ddD") return "direct fallthrough: ${observed()}"
    if (inlined("") != 0 || observed() != "ddDi") return "inline early: ${observed()}"
    if (inlined("x") != 1 || observed() != "ddDiiI") return "lambda-local return: ${observed()}"
    if (inlined("abc") != 3 || observed() != "ddDiiIiLI") return "inline fallthrough: ${observed()}"
    return "OK"
}
