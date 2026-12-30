// WITH_STDLIB
interface Same {
    fun equals(other: Same): Boolean
}

typealias Anything = Any?

data class Overridden(val number: Int) : Same {
    override fun equals(other: Same) = false
}

data class Aliased(val number: Int) {
    override fun equals(other: Anything) = other === this
}

fun box(): String {
    val value: Any = Overridden(1)
    if (value != Overridden(1)) return "generated equals is missing"
    if (Overridden(1).equals(Overridden(1) as Same)) return "overload is not called"
    if (Aliased(1) == Aliased(1)) return "written equals is replaced"
    return "OK"
}
