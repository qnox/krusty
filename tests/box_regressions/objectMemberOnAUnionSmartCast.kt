fun describe(value: Any?): String = when (value) {
    is Number, is Boolean -> value.toString()
    else -> "other"
}

fun hash(value: Any?): Int = when (value) {
    is Number, is Boolean -> value.hashCode()
    else -> 0
}

fun box(): String {
    if (describe(1) != "1") return "fail number"
    if (describe(true) != "true") return "fail boolean"
    if (describe("s") != "other") return "fail other"
    if (hash(7) != 7.hashCode()) return "fail hash"
    if (hash(null) != 0) return "fail null"
    return "OK"
}
