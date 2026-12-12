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

private class Flagged(val enabled: Boolean, val value: String)

private fun safeBoolean(input: Flagged?): String = when (input?.enabled) {
    true -> input.value
    false -> input.value.lowercase()
    null -> "-"
}

private fun stableVar(value: String?): String {
    var current: String? = value
    return when (current) {
        "a" -> accept(current)
        else -> "-"
    }
}

private fun writeOtherVar(value: String?, flag: Boolean): String {
    var other = 0
    return when (value) {
        if (flag) {
            other = 1
            "a"
        } else {
            "b"
        } -> accept(value) + other
        else -> "-" + other
    }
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
    if (safeBoolean(Flagged(true, "O")) != "O" || safeBoolean(Flagged(false, "K")) != "k" || safeBoolean(null) != "-") {
        return "safe boolean candidate"
    }
    if (stableVar("a") != "a" || stableVar("b") != "-" || stableVar(null) != "-") return "stable var"
    if (writeOtherVar("a", true) != "a1" || writeOtherVar("b", false) != "b0" || writeOtherVar(null, false) != "-0") {
        return "write other var"
    }
    return "OK"
}
