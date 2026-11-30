interface Root<T> { fun value(): T }
interface Left<T> : Root<T>
interface Right<T> : Root<T>
interface Leaf<T> : Left<T>, Right<T>

fun interface Local : Leaf<String> { override fun value(): String }
fun interface Primitive : Root<Int> { override fun value(): Int }
fun interface Own { fun value(): String }

fun local(): Local = Local { "OK" }
fun primitive(): Primitive = Primitive { 1 }
fun own(): Own = Own { "OK" }
fun through(root: Root<String>): String = root.value()

fun box(): String {
    if (through(local()) != "OK") return "bridge through the generic parent"
    if (local().value() != "OK") return "own method"
    if (primitive().value() != 1) return "boxing bridge"
    if (own().value() != "OK") return "no parent"
    return "OK"
}
