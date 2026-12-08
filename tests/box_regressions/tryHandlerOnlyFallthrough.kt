// The code after a `try` whose body always leaves the function is reached only through its
// handler. The stdlib lambdas inlined there cast their arguments as everywhere else.
fun parse(text: String): String {
    try {
        return text.toInt().toString()
    } catch (e: NumberFormatException) {
    }
    val marked = text.let { "<" + it + ">" }
    return marked.run { this + text.length }
}

fun box(): String {
    if (parse("12") != "12") return "FAIL number"
    val fallback = parse("Kotlin")
    if (fallback != "<Kotlin>6") return "FAIL fallback $fallback"
    return "OK"
}
