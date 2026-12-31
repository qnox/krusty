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

object Shadowed {
    class Any

    interface Same {
        fun equals(other: Any?): Boolean
    }

    data class Value(val number: Int) : Same {
        override fun equals(other: Any?) = false
    }
}

data class Written(val number: Int) {
    override fun toString() = "written"

    override fun hashCode() = 7

    override fun equals(other: kotlin.Any?) = other === this
}

fun box(): String {
    val value: Any = Overridden(1)
    if (value != Overridden(1)) return "generated equals is missing"
    if (Overridden(1).equals(Overridden(1) as Same)) return "overload is not called"
    if (Aliased(1) == Aliased(1)) return "written equals is replaced"
    if (Shadowed.Value(1) != Shadowed.Value(1)) return "shadowed Any hides the generated equals"

    data class Local(val number: Int) {
        override fun toString() = "local"
    }
    if (Local(1) != Local(1) || Local(1).toString() != "local") return "local data class"
    val written = Written(1)
    if (written.toString() != "written" || written.hashCode() != 7) return "written members"
    if (written == Written(1)) return "written equals is replaced"
    return "OK"
}
