// An inlined body reads its array parameter from the caller's local without a `checkcast` when the
// caller's array only widens to the parameter's erased `Object[]` (`MutableList += Array`).
class Names {
    val values = mutableListOf<String>()

    fun add(vararg names: String) {
        values += names
    }
}

fun box(): String {
    val names = Names()
    names.add("a", "b")
    return if (names.values == listOf("a", "b")) "OK" else "values: ${names.values}"
}
