fun <K, V : Any> Map<K, V>.fetch(key: K, default: V): V = get(key) ?: default

fun pick(values: Map<String, String>, key: String, flag: Boolean): CharSequence =
    if (flag) {
        check(values.size >= 0)
        values.fetch(key, "fallback")
    } else {
        "other"
    }

fun destructured(values: Map<String, String>, expression: String): CharSequence =
    if (":-" in expression) {
        val (name, fallback) = expression.split(":-", limit = 2)
        values.fetch(name, fallback)
    } else {
        values[expression] ?: throw IllegalArgumentException(expression)
    }

fun box(): String {
    val values = hashMapOf("a" to "1")
    if (pick(values, "a", true) != "1") return "Fail hit"
    if (pick(values, "b", true) != "fallback") return "Fail miss"
    if (pick(values, "a", false) != "other") return "Fail else"
    if (destructured(values, "a:-x") != "1") return "Fail destructured hit"
    if (destructured(values, "b:-x") != "x") return "Fail destructured miss"
    if (destructured(values, "a") != "1") return "Fail lookup"
    return "OK"
}
