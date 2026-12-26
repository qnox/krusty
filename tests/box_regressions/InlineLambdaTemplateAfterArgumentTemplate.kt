// WITH_STDLIB
// A string template inside an inline lambda is written after the template of an argument that
// comes before it in the code, so the class's bootstrap methods are numbered in that order.
inline fun join(prefix: String, block: StringBuilder.() -> Unit = {}): String {
    val builder = StringBuilder()
    builder.append(prefix)
    builder.block()
    return builder.toString()
}

fun render(a: String, b: String) = join("$a/x") { append("B $b") }

fun box(): String {
    val result = render("1", "2")
    return if (result == "1/xB 2") "OK" else result
}
