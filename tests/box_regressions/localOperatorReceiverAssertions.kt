fun box(): String {
    operator fun String.get(suffix: String): String = this + suffix
    fun String.append(suffix: String): String = this + suffix

    operator fun String?.get(fallback: Char): String = this ?: fallback.toString()
    operator fun Int.get(expected: Int): Int = this - expected
    operator fun <T : Any> T.unaryMinus(): T = this

    val absent: String? = null
    if ("O"["K"] != "OK" || "O".append("K") != "OK") return "string"
    if (absent['K'] != "K" || 2[2] != 0) return "nullable or primitive"
    return -"OK"
}
