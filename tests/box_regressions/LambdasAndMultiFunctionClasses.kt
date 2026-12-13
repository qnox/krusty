// Several function types alongside a lambda of a third arity in the same program: the lambda's
// table and the class's agree on the number each arity is read from.
class Pair2 : (String) -> String, (String, String) -> String {
    override fun invoke(p1: String): String = p1 + "1"
    override fun invoke(p1: String, p2: String): String = p1 + p2
}
fun twice(f: (String) -> String, s: String): String = f(f(s))
fun both(f: (String, String) -> String): String = f("O", "K")
fun box(): String {
    val p = Pair2()
    if (twice(p, "x") != "x11") return "fail unary"
    if (twice({ it + "!" }, "x") != "x!!") return "fail lambda"
    if (both(p) != "OK") return "fail binary"
    return both { a, b -> a + b }
}
