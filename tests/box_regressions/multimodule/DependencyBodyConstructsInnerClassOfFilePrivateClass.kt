// A library body constructs an inner class of a class private to its file: the inner class's
// constructor takes the private outer class as its dispatch receiver, so its initialization names
// a file-local classifier, on every lane (on Native and Wasm the bodies are lowered from the
// library's KLIB).
// MODULE: lib
private abstract class Handle(protected val id: Int)

private class Dispatcher(private val base: Int) {
    inner class Clear(id: Int) : Handle(id) {
        fun total(): Int = base + id
    }

    fun make(id: Int): Int = Clear(id).total()
}

fun run(id: Int): Int = Dispatcher(1).make(id)

// MODULE: main(lib)
fun box(): String {
    val total = run(41)
    return if (total == 42) "OK" else total.toString()
}
