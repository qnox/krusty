// A dependency body returns an object literal that delegates an interface to a value the body
// holds (`object : Shape by base`) and overrides one member itself.
// MODULE: lib
interface Shape {
    val name: String
    val sides: Int
    fun describe(): String
}

class Square : Shape {
    override val name: String = "square"
    override val sides: Int = 4
    override fun describe(): String = "$name with $sides sides"
}

fun Shape.withSides(otherSides: Int): Shape = object : Shape by this {
    override val sides: Int = otherSides
}

// MODULE: main(lib)
fun box(): String {
    val shape = Square().withSides(5)
    if (shape.name != "square") return "name: ${shape.name}"
    if (shape.sides != 5) return "sides: ${shape.sides}"
    if (shape.describe() != "square with 4 sides") return "describe: ${shape.describe()}"
    return "OK"
}
