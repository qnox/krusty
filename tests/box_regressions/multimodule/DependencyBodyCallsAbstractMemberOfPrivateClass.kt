// A dependency body that calls an abstract member of a class private to its library file links to
// the class's own dispatch slot: no provider declares the member, so the unit realizes the class
// whole. The call here is never reached with an instance of the class. On Native and Wasm the body
// is lowered from the library's KLIB.
// MODULE: lib
private abstract class Shape {
    abstract fun area(): Int
}

fun areaOf(value: Any): Int = if (value is Shape) value.area() else -1

// MODULE: main(lib)
fun box(): String {
    if (areaOf("text") != -1) return "other: ${areaOf("text")}"
    return "OK"
}
