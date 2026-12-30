interface W { val x: String }
interface Codec<T> { fun W.encode(value: T): String }
interface Named { val Int.label: String }
fun <T> codec(encode: W.(T) -> String): Codec<T> = object : Codec<T> {
    override fun W.encode(value: T) = encode(value)
}
fun box(): String {
    abstract class L1 { abstract fun foo(): String }
    open class L2(val s: String) : L1() { override fun foo() = s }
    open class L3(value: String) : L2(value)
    class L5 : L3("O")
    class Labelled : Named {
        override val Int.label: String get() = "K$this"
    }
    val w = object : W { override val x = "w" }
    val c = codec<Int> { "$x$it" }
    val label = with(Labelled()) { 1.label }
    if (with(c) { w.encode(2) } != "w2") return "fail encode"
    if (label != "K1") return "fail label"
    return L5().foo() + label.take(1)
}
