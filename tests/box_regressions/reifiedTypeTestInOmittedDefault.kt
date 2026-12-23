inline fun <reified T> pick(value: Any, tag: String = if (value is T) "T" else "other"): String =
    if (value is T) tag else "no:$tag"

fun text(): Any = "s"

fun box(): String {
    val first = pick<String>(text())
    val second = pick<Int>(text())
    val third = pick<Int>(text(), "given")
    return if (first == "T" && second == "no:other" && third == "no:given") "OK" else "fail:$first:$second:$third"
}
