// A SAM lambda whose converted type applies an intersection (`Pair2<Left & Right>`, solved from the
// written parameter types) is compiled to a class, not an invokedynamic: the intersection cannot
// be named in a method handle.
interface Left { fun l(): String }
interface Right { fun r(): String }
class Both : Left, Right {
    override fun l() = "O"
    override fun r() = "K"
}
fun interface Pair2<T> { fun accept(a: T, b: T) }

@Suppress("UNCHECKED_CAST")
fun <T> pickSam(value: Any, f: Pair2<T>): T { val t = value as T; f.accept(t, t); return t }

fun box(): String {
    val q = pickSam(Both()) { a: Left, b: Right -> }
    return q.l() + q.r()
}
