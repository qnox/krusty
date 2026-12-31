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

fun box(): String {
    val value: Any = Overridden(1)
    if (value != Overridden(1)) return "generated equals is missing"
    if (Overridden(1).equals(Overridden(1) as Same)) return "overload is not called"
    if (Aliased(1) == Aliased(1)) return "written equals is replaced"
    return p.checkShadowed()
}
