// A dependency body that constructs a class of its library with only the leading arguments
// (`Settled(value, handler)`, the rest declared defaults) runs the constructor's default entry on
// every lane: on Native and Wasm the body is lowered from the library's KLIB. Nothing else of the
// library reads the class, so its construction is all the body asks of it.
// MODULE: lib
internal abstract class Handler

internal data class Settled<R>(
    val value: R,
    val handler: Handler? = null,
    val onCancel: ((cause: Throwable, value: R, context: Any?) -> Unit)? = null,
    val resumed: Any? = null,
    val cause: Throwable? = null,
)

class Slot {
    private var state: Any? = null

    fun settle(value: Int, handler: Any?) {
        val current = state
        run { state = Settled(current ?: value, (handler ?: object : Handler() {}) as Handler) }
    }

    fun isSettled(): Boolean = state != null
}

// MODULE: main(lib)
fun box(): String {
    val slot = Slot()
    if (slot.isSettled()) return "FAIL empty"
    slot.settle(4, null)
    if (!slot.isSettled()) return "FAIL settled"
    return "OK"
}
