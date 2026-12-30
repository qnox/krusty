// A dependency body that calls a member of a class private to its library file dispatches to the
// override a subclass declares, abstract member or open one. On Native and Wasm the body is
// lowered from the library's KLIB.
// MODULE: lib
private abstract class Shape {
    abstract fun area(): Int

    open fun corners(): Int = 0
}

private class Square(val side: Int) : Shape() {
    override fun area(): Int = side * side

    override fun corners(): Int = 4
}

fun square(side: Int): Any = Square(side)

fun areaOf(value: Any): Int = if (value is Shape) value.area() else -1

fun cornersOf(value: Any): Int = if (value is Shape) value.corners() else -1

// MODULE: main(lib)
fun box(): String {
    if (areaOf(square(3)) != 9) return "area: ${areaOf(square(3))}"
    if (cornersOf(square(3)) != 4) return "corners: ${cornersOf(square(3))}"
    if (areaOf("text") != -1) return "other: ${areaOf("text")}"
    return "OK"
}
