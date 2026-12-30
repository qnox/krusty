// An override whose result is `Nothing?` answers a member that takes and returns a value class: the
// call through the base class passes the argument on as the override holds it.
OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val s: String)

open class Base {
    open fun vn(x: V?): V? = x

    open fun w(x: V): Any? = "base"

    open fun both(x: V, y: V?): V? = y
}

class O : Base() {
    override fun vn(x: V?) = null

    override fun w(x: V) = null

    override fun both(x: V, y: V?) = null
}

fun box(): String {
    val b: Base = O()
    val got = "${b.vn(V("a"))} ${b.vn(null)} ${b.w(V("a"))} ${b.both(V("a"), V("b"))}"
    return if (got == "null null null null") "OK" else got
}
