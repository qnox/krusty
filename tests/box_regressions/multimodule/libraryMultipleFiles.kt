// A library of several files, two in one package and one in another, whose declarations call each
// other across files; a program linked against the library's KLIB calls into every file.
// MODULE: lib
// FILE: Shapes.kt
package fixture

class Square(val side: Int) {
    fun area(): Int = side * side
}

fun square(side: Int): Square = Square(scale(side))

// FILE: Scaling.kt
package fixture

import fixture.text.describe

var factor = 2

fun scale(value: Int): Int = value * factor

fun report(side: Int): String = describe(square(side).area())

// FILE: Text.kt
package fixture.text

fun describe(area: Int): String = "area $area"

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*
import fixture.text.describe

fun box(): String {
    if (square(3).area() != 36) return "square: ${square(3).area()}"
    factor = 1
    if (report(4) != "area 16") return "report: ${report(4)}"
    if (describe(5) != "area 5") return "describe: ${describe(5)}"
    return "OK"
}
