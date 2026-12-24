// MODULE: lib
// FILE: Lib.kt
package fixture.valuesecondary

class Cell(val value: Int)

private var effects = ""

private fun carrier(mark: String, value: Int): Cell {
    effects += mark
    return Cell(value)
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Toggle(val wrapped: Cell) {
    constructor(enabled: Boolean) : this(carrier("b", if (enabled) 1 else 0))

    constructor(text: String) : this(carrier("s", text.length)) {
        effects += "i${wrapped.value}"
    }

    fun read(): Int = wrapped.value
}

fun throughBoolean(value: Boolean): Int = Toggle(value).read()

fun throughText(value: String): Int = Toggle(value).read()

fun throughPrimary(value: Int): Int = Toggle(Cell(value)).read()

fun observed(): String = effects

// MODULE: main(lib)
// FILE: Main.kt
import fixture.valuesecondary.observed
import fixture.valuesecondary.throughBoolean
import fixture.valuesecondary.throughPrimary
import fixture.valuesecondary.throughText

fun box(): String {
    if (throughBoolean(true) != 1 || throughBoolean(false) != 0) return "Boolean conversion"
    if (observed() != "bb") return "Boolean effects: ${observed()}"
    if (throughText("abc") != 3 || observed() != "bbsi3") return "secondary body: ${observed()}"
    if (throughPrimary(9) != 9 || observed() != "bbsi3") return "primary: ${observed()}"
    return "OK"
}
