fun fromParameter(s: String?): Int {
    s?.let { return it.length }
    return -1
}

fun fromLookup(m: Map<String, String>, k: String): String {
    m[k]?.let { return it }
    return "none"
}

fun fromRun(s: String?): Int {
    s?.run { return length }
    return -1
}

fun multiLine(s: String?): Int {
    s?.let {
        val n = it.length
        return n
    }
    return -1
}

fun box(): String {
    if (multiLine("abcd") != 4 || multiLine(null) != -1) return "fail multiline"

    if (fromParameter("abc") != 3 || fromParameter(null) != -1) return "fail let"
    if (fromLookup(mapOf("a" to "x"), "a") != "x" || fromLookup(emptyMap(), "a") != "none") return "fail lookup"
    if (fromRun("ab") != 2 || fromRun(null) != -1) return "fail run"
    return "OK"
}
