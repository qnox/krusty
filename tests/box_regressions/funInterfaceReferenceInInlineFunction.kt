fun interface Combine {
    fun accept(i: Int, s: String): String
}

fun repeatText(count: Int, text: String): String = text.repeat(count)

inline fun make() = Combine(::repeatText)

fun box(): String {
    val combine = make()
    if (combine.accept(2, "O") != "OO") return "fail: ${combine.accept(2, "O")}"
    return "OK"
}
