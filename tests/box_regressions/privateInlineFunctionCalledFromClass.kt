// A class of the file calls a private top-level inline function: the call inlines the function's
// body, so the file class has no accessor for it.
class Doubler {
    fun apply(value: Int): Int = value.twice()
}

private inline fun Int.twice(): Int = this * 2

fun box(): String {
    if (Doubler().apply(21) != 42) return "fail"
    return "OK"
}
