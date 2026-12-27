// A library body constructs classes nested in a class private to its file, whose superclass is
// another class private to the same file: the nested classes keep a public signature while their
// superclass is a file-local classifier, so their initialization names it, on every lane (on Native
// and Wasm the bodies are lowered from the library's KLIB).
// MODULE: lib
private abstract class Handle(protected val id: Int) : Comparable<Handle> {
    override fun compareTo(other: Handle): Int = id - other.id
}

private class Dispatcher(private val base: Int) {
    inner class Inner(id: Int) : Handle(id) {
        fun total(): Int = base + id
    }

    class Nested(id: Int) : Handle(id) {
        fun total(): Int = id
    }

    fun make(id: Int): Int = Inner(id).total() + Nested(id).total()
}

fun run(id: Int): Int = Dispatcher(1).make(id)

// MODULE: main(lib)
fun box(): String {
    val total = run(10)
    return if (total == 21) "OK" else total.toString()
}
