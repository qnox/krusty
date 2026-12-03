fun interface Combine {
    fun accept(i: Int, s: String): String
}

fun repeatText(count: Int, text: String): String = text.repeat(count)
fun keepText(count: Int, text: String): String = text

fun box(): String {
    if (Combine(::repeatText) != Combine(::repeatText)) return "fail: equal references differ"
    if (Combine(::repeatText) == Combine(::keepText)) return "fail: different references equal"
    return "OK"
}
