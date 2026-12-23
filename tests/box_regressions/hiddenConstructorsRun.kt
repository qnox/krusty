OPTIONAL_JVM_INLINE_ANNOTATION value class Text(val string: String)
OPTIONAL_JVM_INLINE_ANNOTATION value class Count(val n: Int)
interface Reader { fun read(): String }
fun local(t: Text): String {
    class Local { fun bar() = t.string }
    return Local().bar()
}
fun localCount(c: Count): Int {
    class Counted { fun bar() = c.n }
    return Counted().bar()
}
fun anonymous(t: Text): Reader = object : Reader { override fun read() = t.string }
fun box(): String {
    if (local(Text("a")) != "a" || localCount(Count(2)) != 2) return "fail"
    if (anonymous(Text("b")).read() != "b") return "fail"
    return "OK"
}
