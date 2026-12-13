inline fun capture(crossinline f: (String) -> String): () -> String = { f("K") }
fun direct(): String = capture { it + "x" }()
fun inLambda(): String = run { capture { it + "x" } }()
fun inNestedLambda(): String = run { run { capture { it + "y" } } }()
fun box(): String {
    val outer = capture { it + "z" }
    return if (direct() + inLambda() + inNestedLambda() + outer() == "") "fail" else "OK"
}
