enum class Choice {
    ALPHA,
    BETA,
}

inline fun <reified T : Enum<T>> appendEnumValueOf(sb: StringBuilder) {
    sb.appendLine(enumValueOf<T>("ALPHA"))
}

fun box(): String {
    val sb = StringBuilder()
    sb.appendLine(enumValueOf<Choice>("ALPHA"))
    appendEnumValueOf<Choice>(sb)
    return if (sb.toString() == "ALPHA\nALPHA\n") "OK" else "Fail"
}
