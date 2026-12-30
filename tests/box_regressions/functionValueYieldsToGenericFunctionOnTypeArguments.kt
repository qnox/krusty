// A function value's `invoke` declares no type parameters, so `name<T>(…)` passes over the value
// and calls the generic function of the same name.

fun <T> plain(): String = "generic"
fun <T> unary(x: Int): String = "unary$x"
fun <T> Int.extension(): String = "extension$this"

fun box(): String {
    val plain: () -> String = { "value" }
    val unary: (Int) -> String = { "value$it" }
    val extension: Int.() -> String = { "value$this" }
    if (plain<Int>() != "generic") return "plain: ${plain<Int>()}"
    if (unary<Int>(1) != "unary1") return "unary: ${unary<Int>(1)}"
    if (2.extension<Int>() != "extension2") return "extension: ${2.extension<Int>()}"
    if (plain() + unary(3) + 4.extension() != "valuevalue3value4") return "values"
    return "OK"
}
