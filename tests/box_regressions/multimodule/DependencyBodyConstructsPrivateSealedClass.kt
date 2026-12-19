// MODULE: lib
// FILE: Library.kt
package fixtures

private sealed class Shape(val sides: Int)

private class Square : Shape(4)

private class Triangle : Shape(3)

fun squareSides(): Int = Square().sides

fun classify(triangle: Boolean): Int {
    val shape: Shape = if (triangle) Triangle() else Square()
    return when (shape) {
        is Square -> shape.sides * 10
        is Triangle -> shape.sides * 100
    }
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    if (squareSides() != 4) return "fail square"
    if (classify(false) != 40) return "fail classify square"
    if (classify(true) != 300) return "fail classify triangle"
    return "OK"
}
