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

fun box(): String {
    val seen = mutableListOf<String>()
    val results = listOf(escape("a%[b]/*"), chained("xyz").toString(), observed(" q ", seen))
    return if (results == listOf("a%%b(star)", "2", "q") && seen == listOf("q")) "OK" else "$results $seen"
}
