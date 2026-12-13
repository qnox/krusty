// Three arities, with every operand a reference, a machine value, and a mix, so the one class
// holds a direct body in one number and converting stand-ins in others.
class Many : () -> String, (Int) -> String, (String, Int, Boolean) -> String {
    override fun invoke(): String = "a"
    override fun invoke(p1: Int): String = "n" + (p1 + 1)
    override fun invoke(p1: String, p2: Int, p3: Boolean): String =
        if (p3) p1 + p2 else "no"
}
fun box(): String {
    val m = Many()
    val f0: () -> String = m
    val f1: (Int) -> String = m
    val f3: (String, Int, Boolean) -> String = m
    if (f0() != "a") return "fail arity 0"
    if (f1(41) != "n42") return "fail arity 1"
    if (f3("b", 2, true) != "b2") return "fail arity 3"
    return "OK"
}
