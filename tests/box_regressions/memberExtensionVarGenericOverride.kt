abstract class Base<R, V> {
    abstract var R.extVar: V
    abstract var plain: V
}

class Child : Base<CharSequence, Int>() {
    private var b1: Int = 4
    private var b2: Int = 4
    override var CharSequence.extVar: Int
        get() = b1
        set(v) { b1 = v }
    override var plain: Int
        get() = b2
        set(v) { b2 = v }
}

fun Base<CharSequence, Int>.set1(s: String, next: Int) { s.extVar = next }
fun Base<CharSequence, Int>.get1(s: String): Int = s.extVar

fun box(): String {
    val b: Base<CharSequence, Int> = Child()
    b.plain = 7
    if (b.plain != 7) return "plain:${b.plain}"
    b.set1("x", 14)
    val g2 = b.get1("x")
    if (g2 != 14) return "ext:$g2"
    return "OK"
}
