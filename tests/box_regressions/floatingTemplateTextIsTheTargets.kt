// A string template folds a floating-point constant into the text around it only where that text
// is the target's own `toString`. kotlinc-wasm leaves it to the run time, where `1e-5` prints
// `0.00001` rather than the JVM's `1.0E-5`. A `const val` initializer is evaluated by the frontend,
// which renders it as the JVM does on every target.

const val TINY = 1e-5
const val TINY_TEXT = "$TINY"
const val TINY_SUM = "s" + 1e-5

fun runtime(value: Double): String = value.toString()

fun runtime(value: Float): String = value.toString()

fun box(): String {
    val template = "${1e-5}"
    if (template != runtime(1e-5)) return "template: $template"
    val surrounded = "<${1e-5}>"
    if (surrounded != "<" + runtime(1e-5) + ">") return "surrounded: $surrounded"
    val float = "${1e-5f}"
    if (float != runtime(1e-5f)) return "float: $float"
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
