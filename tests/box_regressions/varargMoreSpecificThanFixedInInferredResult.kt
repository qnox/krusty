// The vararg declaration is strictly more specific for these arguments (`String` over `Any`, a
// `(Any) -> String` lambda over `(String) -> String`), so it wins over the fixed-arity one, also
// where the call's declaration has an inferred result.
fun f(x: Any, block: (String) -> String): String = "fixed"
fun f(x: String, vararg keys: Int, block: (Any) -> String): String = "vararg"

fun inferred() = f("x") { it.toString() }

fun box(): String {
    val result = inferred()
    return if (result == "vararg") "OK" else "fail: $result"
}
