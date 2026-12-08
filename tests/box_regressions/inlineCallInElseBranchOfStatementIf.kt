// A `Unit` branch value of an `if` statement carries no line of its own, so an inline call that
// ends the else branch leaves no extra line entry or `nop` before the join.
class Names {
    val values = mutableListOf<String>()

    fun add(single: Boolean, vararg names: String) {
        if (single) values.add(names.first()) else require(single)
    }

    fun addOrCheck(first: Boolean, name: String) {
        if (first) values.add(name) else check(first)
    }
}

fun box(): String {
    val names = Names()
    names.add(true, "a", "b")
    names.add(true, "c", "d")
    names.addOrCheck(true, "e")
    names.addOrCheck(true, "f")
    return if (names.values == listOf("a", "c", "e", "f")) "OK" else "values: ${names.values}"
}
