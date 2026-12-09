private fun accept(value: String): String = value

private fun choose(value: String?): String = when (value) {
    "a", "b" -> accept(value)
    else -> "-"
}

private fun single(value: String?, needle: String): String = when (value) {
    needle -> accept(value)
    else -> "-"
}

private fun nullableAlternative(value: String?, needle: String?): String = when (value) {
    "a", needle -> value ?: "null"
    else -> "-"
}

private fun boolean(value: Boolean?): Boolean = when (value) {
    true -> value
    false -> value
    null -> false
}

private fun afterCandidateWrite(value: String?): String {
    var current = value
    fun clear(): String {
        current = null
        return "yes"
    }
    return when (current) {
        clear() -> current ?: "cleared"
        else -> "-"
    }
}

fun box(): String {
    if (choose("b") != "b" || choose(null) != "-") return "comma alternatives"
    if (single("a", "a") != "a" || single(null, "a") != "-") return "dynamic candidate"
    if (nullableAlternative(null, null) != "null") return "nullable alternative"
    if (afterCandidateWrite("yes") != "cleared") return "saved subject"
    if (!boolean(true) || boolean(false) || boolean(null)) return "boolean candidate"
    return "OK"
}
