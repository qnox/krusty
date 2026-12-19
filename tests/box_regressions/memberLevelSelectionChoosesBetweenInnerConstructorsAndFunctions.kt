// Inferred-return declarations select through the same member level: an argument type or a
// lambda's arity decides between the inner constructor and the same-named function.
class Outer(val tag: String) {
    fun Inner(x: String) = "fun" + x
    inner class Inner(val x: Int) { override fun toString() = tag + x }
    fun implicit() = Inner(1)
    fun implicitFun() = Inner("s")
    fun Make(f: (String) -> Int) = "fun" + f("ab")
    inner class Make(val f: (Int, Int) -> Int) { fun run() = f(2, 3) }
    fun two() = Make { a, b -> a * b }
    fun typed() = Make { s: String -> s.length }
}
fun explicit(o: Outer) = o.Inner(2)
fun explicitFun(o: Outer) = o.Inner("t")
fun explicitLambda(o: Outer) = o.Make { a, b -> a + b }
fun safe(o: Outer?) = o?.Inner(3)
fun box(): String {
    val o = Outer("O")
    if (o.implicit().toString() != "O1") return "implicit"
    if (o.implicitFun() != "funs") return "implicitFun"
    if (o.two().run() != 6) return "two"
    if (o.typed() != "fun2") return "typed"
    if (explicit(o).toString() != "O2") return "explicit"
    if (explicitFun(o) != "funt") return "explicitFun"
    if (explicitLambda(o).run() != 5) return "explicitLambda"
    if (safe(o).toString() != "O3") return "safe"
    return "OK"
}
