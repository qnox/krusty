inline fun <reified T> pick(value: Any, fallback: () -> String = { "fallback" }): String =
    if (value is T) "T" else fallback()

fun text(): Any = "s"

fun box(): String {
    val first = pick<String>(text())
    val second = pick<Int>(text())
    return if (first == "T" && second == "fallback") "OK" else "fail:$first:$second"
}
