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

interface Bounded {
    val <T> T.size: Int where T : CharSequence, T : Comparable<T> get() = length
}

class Plain : Bounded

interface Applied<E> {
    val <T> T.tag: Int where T : List<E>, T : Comparable<T> get() = 1
}

class Concrete : Applied<String>

class Words(private val words: List<String>) : List<String> by words, Comparable<Words> {
    override fun compareTo(other: Words) = 0
}

fun box(): String {
    val first = with(object : Ids {}) { "O".id }
    val sized = with(Plain()) { "OK".size }
    val tagged = with(Concrete()) { Words(listOf("a")).tag }
    if (sized != 2 || tagged != 1) return "sized $sized, tagged $tagged"
    return with(Held) { first + listOf("K").head }
}
