// A nullable function value passed to a generic member keeps that member applicable while the
// builder variable in its parameter is still open, so the call is evidence for the variable.
class Cont<T> {
    var got: Any? = null

    fun <R : T> resume(value: R, onCancellation: ((Throwable, R) -> Unit)?) {
        got = value
        onCancellation?.invoke(Throwable(), value)
    }
}

inline fun <T> suspended(block: (Cont<T>) -> Unit): T {
    val cont = Cont<T>()
    block(cont)
    @Suppress("UNCHECKED_CAST")
    return cont.got as T
}

class Channel<E>(private val item: E, private val handler: ((E) -> Unit)?) {
    private fun bound(): (Throwable, E) -> Unit = { _, value -> handler?.invoke(value) }

    private fun handed() = suspended { cont ->
        val onCancellation = handler?.let { bound() }
        cont.resume(item, onCancellation)
    }

    fun receive(): E = handed()
}

fun box(): String {
    val seen = mutableListOf<String>()
    val watched = Channel("O", { value -> seen.add(value) }).receive()
    val silent = Channel("K", null).receive()
    return if (seen.size == 1) watched + silent else "seen $seen"
}
