// WITH_STDLIB
import kotlin.reflect.KProperty

interface W { val x: String }
interface Codec<T> { fun W.encode(value: T): String }
interface Named { val Int.label: String }
interface Generic { val <T> T.tag: String }
interface Holder<T> {
    fun m(t: T): T
    val T.e: Int
    val T.e2: Int
}
abstract class ProtectedBase<T> {
    protected abstract fun h(t: T): T
}
interface DelegatedRead {
    val Int.e: Int
}
abstract class DelegatedWrite {
    abstract var Int.e: Int
}
class IntPropDelegate {
    var stored = 4
    operator fun getValue(a: Any?, b: KProperty<*>) = stored
    operator fun setValue(a: Any?, b: KProperty<*>, c: Int) {
        stored = c
    }
}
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
    class Tagged : Generic {
        override val <U> U.tag: String get() = "t"
    }
    val holder = object : Holder<String> {
        override fun m(t: String) = t
        override val String.e: Int get() = 1
        override val String.e2 get() = 2
    }
    class ProtectedDerived<T> : ProtectedBase<T>() {
        override fun h(t: T) = t
        fun run(t: T) = h(t)
    }
    class DelegatedVarLocal : DelegatedWrite() {
        override var Int.e by IntPropDelegate()
    }
    class DelegatedLazyLocal : DelegatedRead {
        override val Int.e by lazy { 3 }
    }
    class InferredGetterLocal : DelegatedRead {
        override val Int.e get() = 5
    }
    val w = object : W { override val x = "w" }
    val c = codec<Int> { "$x$it" }
    val label = with(Labelled()) { 1.label }
    if (with(c) { w.encode(2) } != "w2") return "fail encode"
    if (label != "K1") return "fail label"
    if (with(Tagged()) { 1.tag } != "t") return "fail tag"
    if (holder.m("a") != "a") return "fail holder.m"
    if (with(holder) { "a".e + "a".e2 } != 3) return "fail holder.e"
    if (ProtectedDerived<String>().run("p") != "p") return "fail protected"
    val delegatedVar = DelegatedVarLocal()
    if (with(delegatedVar) { 1.e = 9; 1.e } != 9) return "fail delegatedVar"
    if (with(DelegatedLazyLocal()) { 1.e } != 3) return "fail delegatedLazy"
    if (with(InferredGetterLocal()) { 1.e } != 5) return "fail inferredGetter"
    return L5().foo() + label.take(1)
}
