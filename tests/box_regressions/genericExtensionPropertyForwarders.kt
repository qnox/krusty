// WITH_STDLIB
// A class inheriting a generic extension property's default accessors gets forwarders that declare
// the property's type parameters.
interface Ids {
    val <T> T.id: T get() = this
    var <T : Comparable<T>> List<T>.head: T
        get() = first()
        set(value) {}
}

object Held : Ids

fun box(): String {
    val first = with(object : Ids {}) { "O".id }
    return with(Held) { first + listOf("K").head }
}
