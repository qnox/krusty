// kotlinc captures a star receiver once per value, even when a closure can rewrite the variable
// between two of its reads: `s.values` and `s.sink` share one capture, so the call is accepted.
class Slot<T>(val values: MutableList<T>, val sink: MutableList<T>)

fun <T> drain(from: MutableList<T>, between: Unit, to: MutableList<T>) {
    to.addAll(from)
}

fun box(): String {
    val first: Slot<*> = Slot(mutableListOf(1), mutableListOf(2))
    var s: Slot<*> = first
    drain(s.values, run { s = first }, s.sink)
    return if (first.sink.size == 2) "OK" else "fail"
}
