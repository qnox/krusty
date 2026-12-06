// Every runtime representation renders the same floating-point value as the target's typed
// toString. Before 2.5 Kotlin/Wasm leaves body constants to the runtime, which renders 1e-5 as
// 0.00001. The 2.5 formatter and const initializers render it as 1.0E-5.

const val TINY = 1e-5
const val TINY_TEXT = "$TINY"
const val TINY_SUM = "s" + 1e-5

fun runtime(value: Double): String = value.toString()

fun runtime(value: Float): String = value.toString()

fun nullableDouble(value: Double?): String = "$value"

fun nullableFloat(value: Float?): String = "$value"

fun erased(value: Any?): String = value.toString()

fun box(): String {
    val template = "${1e-5}"
    if (template != runtime(1e-5)) return "template: $template"
    val surrounded = "<${1e-5}>"
    if (surrounded != "<" + runtime(1e-5) + ">") return "surrounded: $surrounded"
    val float = "${1e-5f}"
    if (float != runtime(1e-5f)) return "float: $float"
    if (nullableDouble(1e-5) != template || erased(1e-5) != template) return "boxed Double"
    if (nullableFloat(1e-5f) != float || erased(1e-5f) != float) return "boxed Float"
    if (nullableDouble(null) != "null" || nullableFloat(null) != "null") return "null"
    val constant = "$TINY"
    if (constant != runtime(TINY)) return "constant: $constant"
    val product = "${TINY * 2}"
    if (product != runtime(2e-5)) return "product: $product"
    val plus = "p" + 1e-5
    if (plus != "p" + runtime(1e-5)) return "plus: $plus"
    val called = 1e-5.toString()
    if (called != runtime(1e-5)) return "toString: $called"
    if (TINY_TEXT != "1.0E-5") return "const val: $TINY_TEXT"
    if (TINY_SUM != "s1.0E-5") return "const val sum: $TINY_SUM"
    return "OK"
}
