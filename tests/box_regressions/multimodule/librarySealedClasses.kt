// WITH_STDLIB
// MODULE: lib
// FILE: lib.kt
package lib

sealed class Shape {
    class Circle(val radius: Int) : Shape()

    object Empty : Shape()
}

class Square(val side: Int) : Shape()

fun circle(): Shape = Shape.Circle(3)

fun empty(): Shape = Shape.Empty

fun square(): Shape = Square(4)

fun describe(shape: Shape): String = when (shape) {
    is Shape.Circle -> "C" + shape.radius
    Shape.Empty -> "E"
    is Square -> "S" + shape.side
}

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String {
    if (describe(circle()) != "C3") return "circle"
    if (describe(empty()) != "E") return "empty"
    if (describe(square()) != "S4") return "square"
    return "OK"
}
