// WITH_STDLIB
// A `super` call made from a lambda, a local function or an anonymous object hands back the same
// value class carrier as one made from the member itself.
import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val s: String)
OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val n: Int)
OPTIONAL_JVM_INLINE_ANNOTATION
value class A(val a: Any)
open class B {
    open fun g(): V = V("g")
    open fun n(): N = N(1)
    open fun a(): A = A("a")
    open fun maybe(): V? = null
    open fun take(v: V): V = v
    open val p: N get() = N(2)
    open suspend fun later(): V = V("later")
}
class C : B() {
    fun k() = { super.g() }
    fun kn() = { super.n() }
    fun ka() = { super.a() }
    fun km() = { super.maybe() }
    fun kt() = { super.take(V("t")).s }
    fun nested() = { { super.g().s }() }
    fun local(): String {
        fun inner() = super.g()
        return inner().s
    }
    fun obj(): () -> V {
        return object : () -> V {
            override fun invoke(): V = super@C.g()
        }
    }
    fun susp(): String {
        var r = "no"
        val block: suspend () -> V = { super.later() }
        suspend { block().s }.startCoroutine(
            Continuation(EmptyCoroutineContext) { r = it.getOrThrow() }
        )
        return r
    }
}
fun box(): String {
    val c = C()
    val got = "${c.k()().s} ${c.kn()().n} ${c.ka()().a} ${c.km()()} ${c.kt()()} ${c.nested()()} ${c.local()} ${c.obj()().s} ${c.susp()}"
    return if (got == "g 1 a null t g g g later") "OK" else got
}
