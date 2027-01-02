// WITH_STDLIB

fun codeMax(text: CharSequence): Int = text.maxOf<Int> { it.code }

fun codeLongMin(text: String): Long = text.minOf<Long> { it.code.toLong() }

fun box(): String {
    if (codeMax("ab") != 98) return "codeMax"
    if (codeLongMin("ba") != 97L) return "codeLongMin"
    return "OK"
}
