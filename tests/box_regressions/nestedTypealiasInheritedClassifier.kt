// WITH_STDLIB
// A nested typealias sees a nested class inherited from a superclass. The member
// type is that inherited class.

open class Base {
    class Inner(val name: String)
}

class Host : Base() {
    private typealias I = Inner

    fun read(value: I): String = value.name
}

fun box(): String {
    val read = Host().read(Base.Inner("n"))
    if (read != "n") return read
    return "OK"
}
