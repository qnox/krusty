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

interface Bounded<E> {
    val <T : E> T.same: T get() = this
}

object Texts : Bounded<String>

fun box(): String {
    val first = with(object : Ids {}) { "O".id }
    return with(Held) { first + with(Texts) { listOf("K").head.same } }
}
