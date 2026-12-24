// A property reference the program uses only as a function prints as `property NAME (Kotlin
// reflection is not available)` through its own type, an erased `Any` and a type parameter, as one
// used as a `KProperty` does.

class A(val q: String)

fun <T> render(value: T): String = "$value"

fun box(): String {
    val a = A("a")
    val bound: () -> String = a::q
    val unbound: (A) -> String = A::q
    val library: () -> Int = "OK"::length
    val expectedQ = "property q (Kotlin reflection is not available)"
    if (bound.toString() != expectedQ) return "bound: $bound"
    if (unbound.toString() != expectedQ) return "unbound: $unbound"
    if (render(library) != "property length (Kotlin reflection is not available)") return "library: ${render(library)}"
    val any: Any = bound
    if (any.toString() != expectedQ) return "any: $any"
    return "OK"
}
