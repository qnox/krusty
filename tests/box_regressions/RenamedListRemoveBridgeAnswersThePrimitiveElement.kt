// TARGET_BACKEND: JVM
// WITH_STDLIB
// PLATFORM-SPECIFIC: the final `remove(int)` entry of a `java.util.AbstractList` subclass is a JVM
// bridge, read back through Java reflection.
class Ints : java.util.AbstractList<Int>(), MutableList<Int> {
    override val size: Int get() = 1
    override fun get(index: Int): Int = 7
    override fun removeAt(index: Int): Int = 40 + index
}

class Longs : java.util.AbstractList<Long>(), MutableList<Long> {
    override val size: Int get() = 1
    override fun get(index: Int): Long = 7L
    override fun removeAt(index: Int): Long = 50L + index
}

// Without an interface that declares `removeAt`, the entry keeps the Java superclass's box.
class Unlisted : java.util.AbstractList<Int>() {
    override val size: Int get() = 1
    override fun get(index: Int): Int = 7
}

class CollectionOnly : java.util.AbstractList<Int>(), MutableCollection<Int> {
    override val size: Int get() = 1
    override fun get(index: Int): Int = 7
}

// `java.util.ArrayList` purely implements `MutableList`, so only an interface listed before it
// restates the member.
class ArrayAfter : java.util.ArrayList<Int>(), MutableList<Int>

class ArrayBefore : MutableList<Int>, java.util.ArrayList<Int>()

// A Kotlin superclass has its own final entry, which a subclass must not repeat.
open class OpenArray : java.util.ArrayList<Int>()

class ListedArray : OpenArray(), MutableList<Int>

abstract class OpenAbstract : java.util.AbstractList<Int>()

abstract class ListedAbstract : OpenAbstract(), MutableList<Int>

private fun removeByPosition(type: Class<*>): String =
    type.declaredMethods
        .filter { it.name == "remove" && it.parameterTypes.singleOrNull() == Integer.TYPE }
        .map { it.returnType.name }
        .sorted()
        .joinToString()

fun box(): String {
    val ints = removeByPosition(Ints::class.java)
    if (ints != "int, java.lang.Object") return "Int element: $ints"
    val longs = removeByPosition(Longs::class.java)
    if (longs != "java.lang.Object, long") return "Long element: $longs"
    val unlisted = removeByPosition(Unlisted::class.java)
    if (unlisted != "java.lang.Integer") return "no listed interface: $unlisted"
    val collection = removeByPosition(CollectionOnly::class.java)
    if (collection != "java.lang.Integer") return "MutableCollection: $collection"
    val after = removeByPosition(ArrayAfter::class.java)
    if (after != "java.lang.Integer") return "interface after ArrayList: $after"
    val before = removeByPosition(ArrayBefore::class.java)
    if (before != "int") return "interface before ArrayList: $before"
    if (removeByPosition(ListedArray::class.java) != "") return "repeated over ArrayList"
    if (removeByPosition(ListedAbstract::class.java) != "") return "repeated over AbstractList"
    if (ListedArray().also { it.add(1) }.removeAt(0) != 1) return "ListedArray removeAt"
    if (Ints().removeAt(2) != 42) return "Int removeAt"
    if (Longs().removeAt(2) != 52L) return "Long removeAt"
    val erased: java.util.AbstractList<Int> = Ints()
    if (erased.removeAt(3) != 43) return "through AbstractList"
    return "OK"
}
