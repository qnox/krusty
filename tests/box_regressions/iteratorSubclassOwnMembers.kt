// An open iterator class keeps its own open and final members next to the runtime-answered ones.
open class Walk : Iterator<Int> {
    private var n = 0
    override fun hasNext() = n < 2
    override fun next() = n++
    open fun label(): String = "base"
    fun fin(): String = "fin"
}
class Sub : Walk() { override fun label() = "sub" }
fun box(): String {
    val w: Walk = Sub()
    if (w.label() != "sub") return "F1"
    if (w.fin() != "fin") return "F2"
    var s = 0
    while (w.hasNext()) s += w.next()
    if (s != 1) return "F3"
    return "OK"
}
