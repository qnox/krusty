interface Ex
open class Base : Ex
class Local(val t: Long = 5) : Base()

class F {
    fun m(a: Ex, b: Any, c: CharSequence, d: Collection<String>, e: Local, f: Base, g: String? = null): Int =
        d.size + (g?.length ?: 0)

    fun t(l: Local, al: ArrayList<String>): Int = m(l, "s", "t", al, l, l)
    fun u(l: Local, al: ArrayList<String>, ex: Ex): Int = m(ex, ex, "t", al, l, Local())
    fun v(): Int = m(Local(), "s", "t", arrayListOf("a"), Local(1L), Local())
}

fun top(a: Ex, b: String = "d"): Int = b.length + (if (a is Local) 1 else 0)

fun box(): String {
    val f = F()
    val l = Local()
    if (f.t(l, arrayListOf("a", "b")) != 2) return "t"
    if (f.u(l, arrayListOf("a"), l) != 1) return "u"
    if (f.v() != 1) return "v"
    if (top(Local()) != 2) return "top"
    return "OK"
}
