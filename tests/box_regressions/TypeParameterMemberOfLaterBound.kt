// A value of a type parameter has the members of every bound. A member declared only on a later
// bound is called on the value itself, whichever bound the parameter erases to.
interface Marker {
    fun mark(): String
}

interface Other {
    fun other(): String
}

open class Base(val name: String) {
    fun greet(): String = "hi $name"
}

class Both(name: String) : Base(name), Marker, Other, Comparable<Both> {
    override fun mark(): String = "mark $name"
    override fun other(): String = "other $name"
    override fun compareTo(other: Both): Int = name.compareTo(other.name)
}

fun <T> classMember(value: T): String where T : Marker, T : Base = value.name + value.greet()

fun <T> laterInterface(value: T): String where T : Other, T : Marker = value.other() + value.mark()

fun <T> libraryBound(value: T, than: T): Int where T : Other, T : Comparable<T> =
    value.compareTo(than)

class Holder<T>(val value: T) where T : Other, T : Marker {
    fun marked(): String = value.mark()
}

fun box(): String {
    val both = Both("x")
    if (classMember(both) != "xhi x") return "class member: ${classMember(both)}"
    if (laterInterface(both) != "other xmark x") return "later interface: ${laterInterface(both)}"
    if (libraryBound(both, Both("y")) >= 0) return "library bound"
    if (Holder(both).marked() != "mark x") return "holder: ${Holder(both).marked()}"
    return "OK"
}
