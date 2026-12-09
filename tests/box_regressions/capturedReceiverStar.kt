// A member of a projected receiver is read through one capture of the projection, so a call that
// takes two members of the same stable receiver binds its type variable to that capture.
interface Sink<in T> {
    fun accept(value: T)
}

class Slot<T>(val values: MutableList<T>, val sink: Sink<T>, var current: T)

class Recorder : Sink<Any?> {
    var seen = 0
    override fun accept(value: Any?) {
        seen++
    }
}

fun <P> drain(values: MutableList<P>, sink: Sink<P>): Int {
    for (value in values) sink.accept(value)
    return values.size
}

fun <P> sizes(first: MutableList<P>, second: MutableList<P>): Int = first.size + second.size

fun <P> put(values: MutableList<P>, value: P) {
    values.add(value)
}

fun <P> rotate(values: MutableList<P>, sink: Sink<P>) {
    if (values.isNotEmpty()) sink.accept(values.removeAt(0))
}

fun viaParameter(slot: Slot<*>): Int = drain(slot.values, slot.sink)

fun viaLocal(slot: Slot<*>): Int {
    val alias = slot
    return drain(alias.values, alias.sink) + sizes(alias.values, alias.values)
}

fun Slot<*>.viaExtension(): Int = drain(values, sink) + sizes(values, values)

fun viaWith(slot: Slot<*>): Int = with(slot) { drain(values, sink) }

fun viaLet(slot: Slot<*>): Int = slot.let { drain(it.values, it.sink) }

fun viaSafeCall(slot: Slot<*>?): Int? = if (slot == null) null else drain(slot.values, slot.sink)

fun viaInProjection(slot: Slot<in String>): Int {
    put(slot.values, "added")
    return slot.values.size
}

fun viaOutProjection(slot: Slot<out CharSequence>): Int {
    rotate(slot.values, slot.sink)
    return slot.values.size
}

fun box(): String {
    val recorder = Recorder()
    val slot = Slot(mutableListOf("a", "b", "c"), recorder, "a")
    if (viaParameter(slot) != 3) return "parameter"
    if (viaLocal(slot) != 9) return "local"
    if (slot.viaExtension() != 9) return "extension"
    if (viaWith(slot) != 3) return "with"
    if (viaLet(slot) != 3) return "let"
    if (viaSafeCall(slot) != 3) return "safe call"
    if (viaSafeCall(null) != null) return "null"
    if (recorder.seen != 18) return "sink ${recorder.seen}"
    val strings = Slot<String>(mutableListOf("x"), recorder, "x")
    if (viaInProjection(strings) != 2) return "in projection"
    val texts = Slot<CharSequence>(mutableListOf("p", "q"), recorder, "p")
    if (viaOutProjection(texts) != 1) return "out projection"
    return "OK"
}
