// A library body that calls a member of a public class through two classes private to their file
// that do not override it, on every lane (on Native and Wasm the bodies are lowered from the
// library's KLIB).
// MODULE: lib
open class Base {
    open fun label(): String = "base"
}

private open class Mid : Base()

private class Leaf : Mid()

fun leafLabel(): String = Leaf().label()

// MODULE: main(lib)
fun box(): String {
    val label = leafLabel()
    return if (label == "base") "OK" else label
}
