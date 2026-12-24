// WITH_STDLIB
// MODULE: lib
// FILE: lib.kt
package lib

interface Named {
    val label: String
}

abstract class Shape {
    abstract val sides: Int
    val description: String get() = "shape of " + sides
}

class Square : Shape() {
    override val sides: Int get() = 4
}

class Tag(val text: String) : Named {
    override val label: String get() = "#" + text
}

fun square(): Shape = Square()

fun describe(shape: Shape): String = shape.description

fun tag(text: String): Named = Tag(text)

fun labelOf(named: Named): String = named.label

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String {
    if (describe(square()) != "shape of 4") return "describe"
    if (square().sides != 4) return "sides"
    if (labelOf(tag("a")) != "#a") return "labelOf"
    if (tag("b").label != "#b") return "label"
    return "OK"
}
