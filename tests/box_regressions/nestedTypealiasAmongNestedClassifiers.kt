// WITH_STDLIB
// kotlinc writes a class's typealiases with its nested classifiers in declaration order, so an alias
// name is interned between the names of the nested classes declared around it.
class Host {
    private typealias First = String
    class Left
    fun read(value: First): Int = value.length
    class Right
    private typealias Second = Int
    fun twice(value: Second): Int = value * 2
}

fun box(): String {
    val host = Host()
    if (host.read("ab") != 2) return "read"
    if (host.twice(3) != 6) return "twice"
    return "OK"
}
