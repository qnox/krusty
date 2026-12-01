// A `final override` of a property a dependency superclass declares is final in its class, so a
// read through that class calls it directly, while a plain `override` still dispatches.
// MODULE: lib
open class Shape {
    open val sides: Int = 0
}

// MODULE: main(lib)
class Square : Shape() {
    final override val sides: Int = 4
}

open class Polygon : Shape() {
    override val sides: Int = 5
}

class Hexagon : Polygon() {
    override val sides: Int = 6
}

fun box(): String {
    val square = Square()
    if (square.sides != 4) return "final override ${square.sides}"
    val polygon: Polygon = Hexagon()
    if (polygon.sides != 6) return "override ${polygon.sides}"
    val shape: Shape = Square()
    if (shape.sides != 4) return "through the dependency type ${shape.sides}"
    return "OK"
}
