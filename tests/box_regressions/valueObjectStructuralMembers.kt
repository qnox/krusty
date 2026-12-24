// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +FullValueClasses
// A `value object` is a full value class without properties: it declares `toString`, `hashCode`
// and `equals` like any final one and, not being data, hashes to 0.

value object Top

class Outer {
    value object Nested
}

fun box(): String {
    val top: Any = Top
    if (Top.toString() != "Top") return Top.toString()
    if (Top.hashCode() != 0 || Outer.Nested.hashCode() != 0) return "hash"
    if (top == Outer.Nested || Top != Top) return "equals"
    if (Outer.Nested.toString() != "Nested") return Outer.Nested.toString()
    return "OK"
}
