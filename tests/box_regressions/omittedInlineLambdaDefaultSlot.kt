inline fun pick(value: Any, fallback: () -> String = { "fallback" }): String =
    if (value is String) "T" else fallback()

fun text(): Any = "s"

fun box(): String {
    val first = pick(text())
    val second = pick(text())
    val third = pick(text()) { "given" }
    return if (first == "T" && second == "T" && third == "T") "OK" else "fail:$first:$second:$third"
}
