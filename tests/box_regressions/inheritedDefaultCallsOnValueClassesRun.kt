interface I {
    val x: Int
    fun doubled(): Int = x * 2
    fun add(n: Int): Int = x + n
    val y: Int get() = x + 1
    var z: Int
        get() = x + 2
        set(value) {}
}
interface G<T> { fun echo(t: T): T = t }
OPTIONAL_JVM_INLINE_ANNOTATION value class V(override val x: Int) : I, G<String> { fun inside() = doubled() }
OPTIONAL_JVM_INLINE_ANNOTATION value class S(val s: String) : I { override val x: Int get() = s.length }
fun function(v: V) = v.doubled()
fun argument(v: V) = v.add(3)
fun getter(v: V) = v.y
fun setter(v: V) { v.z = 7 }
fun specialized(v: V) = v.echo("q")
fun safe(v: V?) = v?.doubled()
fun reference(s: S) = s.doubled()
fun supertype(i: I) = i.doubled()
fun box(): String {
    val v = V(21)
    setter(v)
    val total = function(v) + argument(v) + getter(v) + v.inside() + reference(S("ab"))
    if (total != 42 + 24 + 22 + 42 + 4) return "total " + total
    if (specialized(v) != "q" || safe(null) != null || safe(v) != 42) return "fail"
    return if (supertype(v) == 42) "OK" else "supertype"
}
