// A dependency body that constructs a class private to its library file with only the leading
// arguments (`Settled(value, tag)`, the rest declared defaults) runs the constructor's
// default-argument entry on every lane: on Native and Wasm the body is lowered from the library's
// KLIB, and the class with it.
// MODULE: lib
private class Tag(val name: String)

private data class Settled<R>(
    val value: R,
    val tag: Tag? = null,
    val onCancel: ((cause: Throwable, value: R, context: Any?) -> Unit)? = null,
    val resumed: Any? = null,
    val cause: Throwable? = null,
)

class Slot {
    private var state: Any? = null

    fun settle(value: Int, name: String) {
        val current = state
        run { state = Settled(current ?: value, Tag(name)) }
    }

    fun describe(): String {
        val settled = state as? Settled<*> ?: return "empty"
        return "${settled.value}/${settled.tag?.name}/${settled.onCancel}/${settled.resumed}/${settled.cause}"
    }
}

// MODULE: main(lib)
fun box(): String {
    val slot = Slot()
    if (slot.describe() != "empty") return "FAIL empty: ${slot.describe()}"
    slot.settle(4, "h")
    if (slot.describe() != "4/h/null/null/null") return "FAIL settled: ${slot.describe()}"
    return "OK"
}
