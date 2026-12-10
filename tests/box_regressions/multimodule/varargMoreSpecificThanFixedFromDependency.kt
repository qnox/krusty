// MODULE: lib
// The vararg declaration is strictly more specific for these arguments, so it wins over the
// fixed-arity one when both are dependency declarations, and its lambda decides the result.
fun <R> f(x: Any, block: (String) -> R): R = block("fixed")
fun <R> f(x: String, vararg keys: Int, block: (Any) -> R): R = block("vararg")

// MODULE: main(lib)
fun inferred() = f("x") { it }

fun describe(value: String): String = "String"
fun describe(value: Any): String = "Any"

fun box(): String {
    val result = describe(inferred())
    return if (result == "Any") "OK" else "fail: $result"
}
