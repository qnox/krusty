// WITH_STDLIB

// An inline library call that starts on a later line than its receiver: kotlinc starts the call's
// line at the store of the receiver into the lambda's parameter, and the inliner's leading `nop`
// is cleaned because that line holds the parameter's store.
fun escape(text: String): String =
    text
        .replace("%", "%%")
        .let { escaped ->
            val pattern = "\\[([^\\]]+)\\]".toRegex()
            pattern.replace(escaped) { match ->
                match.groupValues[1]
            }
        }
        .replace("/*", "(star)")

fun chained(text: String): Int =
    text
        .substring(1)
        .let { rest -> rest.length }

fun observed(text: String, seen: MutableList<String>): String =
    text
        .trim()
        .also { seen.add(it) }

fun wrap(text: String): String = text

// The receiver declares a local of its own; the call's line still belongs to the parameter's store.
fun nested(flag: Boolean): Int =
    wrap(
        if (flag) {
            val inner = "xy"
            inner
        } else "z"
    )
        .let { it.length }

fun box(): String {
    val seen = mutableListOf<String>()
    val results = listOf(escape("a%[b]/*"), chained("xyz").toString(), observed(" q ", seen), nested(true).toString())
    return if (results == listOf("a%%b(star)", "2", "q", "2") && seen == listOf("q")) "OK" else "$results $seen"
}
