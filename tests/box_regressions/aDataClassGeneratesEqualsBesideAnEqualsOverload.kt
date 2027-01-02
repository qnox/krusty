// WITH_STDLIB
// FILE: shadowed.kt
package p

class Any

interface S {
    fun equals(o: Any?): Boolean
}

data class D(val n: Int) : S {
    override fun equals(o: Any?) = false
}

fun checkShadowed(): String {
    if (D(1) != D(1)) return "shadowed generated equals is missing"
    if (D(1) == D(2)) return "shadowed generated equals is wrong"
    if (D(1).equals(Any())) return "shadowed overload is not called"
    return "OK"
}

// FILE: main.kt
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
    // A local class publishes its signatures apart from the file's classes.
    data class Local(val number: Int) {
        override fun toString() = "local"
    }
    if (Local(1) != Local(1) || Local(1).toString() != "local") return "local data class"
    val written = Written(1)
    if (written.toString() != "written" || written.hashCode() != 7) return "written members"
    if (written == Written(1)) return "written equals is replaced"
    return p.checkShadowed()
}
