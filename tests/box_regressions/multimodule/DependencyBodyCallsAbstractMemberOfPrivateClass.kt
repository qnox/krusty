// A dependency body that calls an abstract member of a class private to its library file links to
// the class's own dispatch slot: no provider declares the member, so the unit realizes the class
// whole, and the override a private subclass declares fills that slot. On Native and Wasm the body
// is lowered from the library's KLIB.
// MODULE: lib
private abstract class Shape {
    abstract fun area(): Int
}

private class Square(val side: Int) : Shape() {
    override fun area(): Int = side * side
}

fun square(side: Int): Any = Square(side)

fun areaOf(value: Any): Int = if (value is Shape) value.area() else -1

// MODULE: main(lib)
fun box(): String {
    if (areaOf(square(3)) != 9) return "area: ${areaOf(square(3))}"
    if (areaOf("text") != -1) return "other: ${areaOf("text")}"
    return "OK"
}
