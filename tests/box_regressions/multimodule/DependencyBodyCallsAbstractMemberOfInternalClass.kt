// A dependency body that calls an abstract member of a generic class internal to its library, on a
// star-projected receiver inside an inline lambda, is lowered even where the program never constructs a subclass.
// MODULE: lib
internal interface Pending

internal abstract class Node<N : Node<N>> {
    var next: N? = null
}

internal abstract class Slot<S : Slot<S>> : Node<S>(), Pending {
    abstract fun cancelled(index: Int, cause: Throwable?, tag: String)
}

internal class Cell(val base: Int) : Slot<Cell>() {
    override fun cancelled(index: Int, cause: Throwable?, tag: String) {
        log += "$tag${base + index}${cause?.message ?: "-"};"
    }
}

private var log = ""

private inline fun guarded(block: () -> Unit) {
    try {
        block()
    } catch (e: IllegalStateException) {
        log += "failed;"
    }
}

private fun notify(slot: Slot<*>, cause: Throwable?) {
    guarded { slot.cancelled(2, cause, "c") }
}

fun cell(base: Int): Any = Cell(base)

fun cancelAll(value: Any, message: String?): String {
    log = ""
    if (value is Slot<*>) notify(value, message?.let { IllegalStateException(it) })
    return log
}

// MODULE: main(lib)
fun box(): String {
    if (cancelAll("text", "why") != "") return "other: ${cancelAll("text", "why")}"
    return "OK"
}
