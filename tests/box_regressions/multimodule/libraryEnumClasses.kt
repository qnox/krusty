// WITH_STDLIB
// MODULE: lib
// FILE: lib.kt
package lib

enum class Mode(val code: Int) {
    FIRST(1),
    SECOND(2),
    THIRD(3);

    fun doubled(): Int = code * 2
}

enum class Plain { A, B }

enum class WithSecondary(val value: Int) {
    THROUGH_PRIMARY(3),
    THROUGH_SECONDARY("secondary");

    constructor(text: String) : this(7)
}

fun mode(): Mode = Mode.SECOND

fun plain(): Plain = Plain.B

fun describe(mode: Mode): String = when (mode) {
    Mode.FIRST -> "F"
    Mode.SECOND -> "S"
    Mode.THIRD -> "T"
}

fun twice(mode: Mode): Int = mode.doubled()

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String {
    if (describe(mode()) != "S") return "describe"
    if (twice(Mode.THIRD) != 6) return "twice"
    if (plain().name != "B") return "plain"
    if (WithSecondary.THROUGH_PRIMARY.value != 3) return "primary constructor"
    if (WithSecondary.THROUGH_SECONDARY.value != 7) return "secondary constructor"
    return "OK"
}
