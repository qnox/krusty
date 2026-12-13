// WITH_STDLIB
// A nested typealias sees a class declared in its owner's companion object. The member
// type is that companion class.

class Host {
    companion object {
        class Inner(val name: String)
    }
    private typealias I = Inner

    fun read(value: I): String = value.name
}

fun box(): String {
    val read = Host().read(Host.Companion.Inner("n"))
    if (read != "n") return read
    return "OK"
}
