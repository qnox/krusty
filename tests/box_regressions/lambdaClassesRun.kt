OPTIONAL_JVM_INLINE_ANNOTATION value class Tag(val name: String)
OPTIONAL_JVM_INLINE_ANNOTATION value class Count(val n: Int)
fun label(f: (Tag) -> String, t: Tag): String = f(t)
fun echo(f: (Tag?) -> Tag?, t: Tag?): Tag? = f(t)
fun total(f: (Count) -> Int, c: Count): Int = f(c)
class Owner(private val secret: String) {
    fun read(t: Tag): String = label({ secret }, t)
}
fun box(): String {
    val a = label({ it.name }, Tag("O"))
    val b = echo({ it }, Tag("K"))
    val none = echo({ it }, null)
    var suffix = ""
    val c = label({ suffix = "!"; it.name }, Tag("-"))
    val d = total({ it.n + 1 }, Count(1))
    val e = Owner("s").read(Tag("x"))
    val u = Tag("u")
    val f = label({ u.name }, Tag("v"))
    if (none != null || c != "-" || suffix != "!" || d != 2 || e != "s" || f != "u") return "fail"
    return a + b!!.name
}
