open class Base

class Derived : Base() {
    fun onlyDerived(): String = "derived"
}

fun Base.describe(): String {
    if (this !is Derived) return "base"
    return with(Unit) { onlyDerived() }
}

fun box(): String {
    if (Derived().describe() != "derived") return "fail derived: ${Derived().describe()}"
    if (Base().describe() != "base") return "fail base: ${Base().describe()}"
    return "OK"
}
