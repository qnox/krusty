// Overriding a generic interface member instantiated with `Unit` (such as
// `fun <R : T> resume(value: R, ...)` when delegating `Base<Unit> by impl`) recognizes that the
// override's `R : Unit` matches the inherited `R : kotlin.Unit` bound instead of generating a
// duplicate forwarder.
interface Base<in T> {
    fun <R : T> resume(value: R, cb: ((R) -> Unit)?): String
    fun ping(): String
}

open class Impl<in T>(private val tag: String) : Base<T> {
    override fun <R : T> resume(value: R, cb: ((R) -> Unit)?): String {
        cb?.invoke(value)
        return "impl:$tag:$value"
    }

    override fun ping(): String = "pong:$tag"
}

class Delegated(val impl: Impl<Unit>) : Base<Unit> by impl {
    override fun <R : Unit> resume(value: R, cb: ((R) -> Unit)?): String {
        cb?.invoke(value)
        return "override:$value"
    }
}

class Outer(private val prefix: String) {
    inner class InnerDelegated(val impl: Impl<Unit>) : Base<Unit> by impl {
        override fun <R : Unit> resume(value: R, cb: ((R) -> Unit)?): String {
            cb?.invoke(value)
            return "$prefix:$value"
        }
    }
}

fun box(): String {
    var ticks = 0
    val top = Delegated(Impl("A"))
    if (top.ping() != "pong:A") return "fail top ping: ${top.ping()}"
    val r1 = top.resume(Unit) { ticks += 1 }
    if (r1 != "override:kotlin.Unit" || ticks != 1) return "fail top resume: $r1 ticks=$ticks"

    val inner = Outer("O").InnerDelegated(Impl("B"))
    if (inner.ping() != "pong:B") return "fail inner ping: ${inner.ping()}"
    val r2 = inner.resume(Unit) { ticks += 2 }
    if (r2 != "O:kotlin.Unit" || ticks != 3) return "fail inner resume: $r2 ticks=$ticks"
    return "OK"
}
