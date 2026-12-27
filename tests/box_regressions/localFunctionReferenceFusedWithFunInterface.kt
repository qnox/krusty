fun interface Callback {
    fun call(): String
}

private fun wrap(callback: Callback): Any = callback

fun box(): String {
    fun first(): String = "first"
    fun second(): String = "second"
    fun String.suffixed(): String = this + "!"

    val one = wrap(::first)
    if (one != wrap(::first)) return "fail: the same local function is not equal"
    if (one == wrap(::second)) return "fail: different local functions are equal"
    if (wrap("a"::suffixed) != wrap("a"::suffixed)) return "fail: equal receivers differ"
    if (wrap("a"::suffixed) == wrap("b"::suffixed)) return "fail: different receivers are equal"
    return (one as Callback).call().let { if (it == "first") "OK" else "fail: $it" }
}
