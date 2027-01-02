// WITH_STDLIB
OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val s: String)

interface I {
    fun over(v: V): V
    val p: V
}

interface G<T> {
    fun g(t: T): T
}

private val widened = object : I {
    override fun over(v: V): V = v
    override var p: V = V("w")
}

private val generic = object : G<V> {
    override fun g(t: V): V = t
}

private val o = object {
    fun m(v: V) = v
    fun r(): V = V("a")
    var q: V = V("q")
}

val i = object : I {
    override fun over(v: V): V = v
    override val p: V = V("p")
    fun own(v: V) = v
}

fun box(): String {
    class L {
        fun m(v: V) = v
        val x: V get() = V("x")
        inner class In {
            fun n(v: V) = v
        }
    }
    val l = L()
    widened.p = widened.over(widened.p)
    val written = object {
        var w: V = V("")
    }
    written.w = generic.g(widened.p)

    // References to the same members name them as their declarations do.
    val computed = l::x
    val stored = o::q
    val overriding = i::p
    val function = l::m
    val unbound = L::m
    stored.set(function(computed()))
    if (stored.get().s != "x" || overriding().s != "p" || unbound(l, V("u")).s != "u") return "reference"
    if (computed.name != "x" || function.name != "m") return "reference name"
    return if (written.w.s == "w" && o.m(o.r()).s == "a" && i.over(i.p).s == "p" && l.In().n(l.m(l.x)).s == "x") "OK" else "fail"
}
