// WITH_STDLIB
object Registry {
    fun find(name: String, known: Map<String, String>): String? = known[name]
}

fun elvisOnOwnLine(name: String?, known: Map<String, String>): String {
    return when {
        name != null -> {
            Registry.find(name, known)
                ?: error(
                    "Unknown type: $name. " +
                        "Register it",
                )
        }
        else -> "none"
    }
}

fun statementOnOwnLine(name: String?): String {
    if (name == null) {
        error(
            "Unknown: " +
                "name",
        )
    }
    return name
}

fun valueOnOwnLine(name: String?): String {
    val value = name
        ?: error(
            "Missing: " +
                "value",
        )
    return value
}

fun sameLine(name: String?): String = name ?: error("Same line: " + "value")

fun box(): String {
    val known = mapOf("a" to "b")
    if (elvisOnOwnLine("a", known) != "b") return "Fail found"
    if (elvisOnOwnLine(null, known) != "none") return "Fail none"
    try {
        elvisOnOwnLine("z", known)
        return "Fail elvis"
    } catch (e: IllegalStateException) {
        if (e.message != "Unknown type: z. Register it") return "Fail elvis message: ${e.message}"
    }
    try {
        statementOnOwnLine(null)
        return "Fail statement"
    } catch (e: IllegalStateException) {
        if (e.message != "Unknown: name") return "Fail statement message: ${e.message}"
    }
    if (statementOnOwnLine("s") != "s") return "Fail statement value"
    try {
        valueOnOwnLine(null)
        return "Fail value"
    } catch (e: IllegalStateException) {
        if (e.message != "Missing: value") return "Fail value message: ${e.message}"
    }
    if (valueOnOwnLine("v") != "v") return "Fail value read"
    try {
        sameLine(null)
        return "Fail same line"
    } catch (e: IllegalStateException) {
        if (e.message != "Same line: value") return "Fail same line message: ${e.message}"
    }
    return if (sameLine("ok") == "ok") "OK" else "Fail same line value"
}
