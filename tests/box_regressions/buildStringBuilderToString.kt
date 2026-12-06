// `buildString` hands back its builder's `toString()`, the library's own `StringBuilder` override
// rather than `Any.toString`, so a builder filled in the lambda reaches the caller as a string.
fun render(parts: List<String>): String = buildString {
    for (part in parts) {
        append(part)
        append(',')
    }
    appendLine(length)
}

fun box(): String {
    val text = render(listOf("a", "bc"))
    if (text != "a,bc,5\n") return "FAIL: $text"
    return "OK"
}
