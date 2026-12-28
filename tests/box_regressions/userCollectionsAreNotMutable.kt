// A class of the program that implements only a read-only collection interface is no mutable one,
// whatever the platform answers for the collections its library builds.
class OwnIterator : Iterator<Int> {
    override fun hasNext() = false
    override fun next() = 0
}

class OwnMutableIterator : MutableIterator<Int> {
    override fun hasNext() = false
    override fun next() = 0
    override fun remove() {}
}

class OwnIterable : Iterable<Int> {
    override fun iterator(): Iterator<Int> = OwnIterator()
}

class OwnList : List<Int> by emptyList()

class OwnMutableList : MutableList<Int> by mutableListOf()

fun box(): String {
    val iterator: Any = OwnIterator()
    val mutableIterator: Any = OwnMutableIterator()
    val iterable: Any = OwnIterable()
    val list: Any = OwnList()
    val mutableList: Any = OwnMutableList()
    if (iterator is MutableIterator<*>) return "Iterator is a MutableIterator"
    if (mutableIterator !is MutableIterator<*>) return "MutableIterator is no MutableIterator"
    if (iterable is MutableIterable<*>) return "Iterable is a MutableIterable"
    if (list is MutableList<*>) return "List is a MutableList"
    if (list is MutableCollection<*>) return "List is a MutableCollection"
    if (mutableList !is MutableList<*>) return "MutableList is no MutableList"
    if (mutableList !is MutableCollection<*>) return "MutableList is no MutableCollection"
    return "OK"
}
