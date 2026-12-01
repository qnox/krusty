interface Root<T> { fun value(): T }
interface Left<T> : Root<T>
interface Right<T> : Root<T>
interface Leaf<T> : Left<T>, Right<T>

fun interface Local : Leaf<String> { override fun value(): String }
fun interface Primitive : Root<Int> { override fun value(): Int }
interface Sink<T> { fun put(x: T) }
fun interface IntSink : Sink<Int> { override fun put(x: Int) }
fun interface Own { fun value(): String }

fun local(): Local = Local { "OK" }
fun primitive(): Primitive = Primitive { 1 }
var sunk = 0
fun sink(): IntSink = IntSink { sunk = it }
fun through(sink: Sink<Int>, x: Int) { sink.put(x) }
fun own(): Own = Own { "OK" }
fun through(root: Root<String>): String = root.value()

fun box(): String {
    if (through(local()) != "OK") return "bridge through the generic parent"
    if (local().value() != "OK") return "own method"
    if (primitive().value() != 1) return "boxing bridge"
    through(sink(), 7)
    if (sunk != 7) return "boxed parameter bridge"
    sink().put(8)
    if (sunk != 8) return "own parameter method"
    if (own().value() != "OK") return "no parent"
    return "OK"
}
