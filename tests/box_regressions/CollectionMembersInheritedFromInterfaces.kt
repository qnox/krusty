// A class that takes the members a collection is walked and sized by from an interface's bodies,
// at any depth, is read by the standard library as any other collection is.

interface Sevens : Iterable<Int> {
    override fun iterator(): Iterator<Int> = listOf(7).iterator()
}

interface Deeper : Sevens

class Plain : Sevens

open class Base : Deeper

class Sub : Base()

interface Counter : Iterator<String> {
    var left: Int
    override fun hasNext(): Boolean = left > 0
    override fun next(): String = "n${left--}"
}

class Countdown : Counter {
    override var left: Int = 3
}

interface Pair45 : Collection<String> {
    override val size: Int get() = 2
    override fun iterator(): Iterator<String> = listOf("d", "e").iterator()
}

interface Narrower : Pair45

class Both : Narrower {
    override fun isEmpty(): Boolean = false
    override fun contains(element: String): Boolean = element == "d" || element == "e"
    override fun containsAll(elements: Collection<String>): Boolean = false
}

interface Single : Set<String> {
    override val size: Int get() = 1
    override fun iterator(): Iterator<String> = listOf("s").iterator()
}

class Sack : Single {
    override fun isEmpty(): Boolean = false
    override fun contains(element: String): Boolean = element == "s"
    override fun containsAll(elements: Collection<String>): Boolean = false
}

interface OneEntry : Map<String, String> {
    override val size: Int get() = 1
    override val entries: Set<Map.Entry<String, String>> get() = mapOf("a" to "v").entries
}

class Table : OneEntry {
    override val keys: Set<String> get() = setOf("a")
    override val values: Collection<String> get() = listOf("v")
    override fun isEmpty(): Boolean = false
    override fun containsKey(key: String): Boolean = key == "a"
    override fun containsValue(value: String): Boolean = value == "v"
    override fun get(key: String): String? = if (key == "a") "v" else null
}

interface Letters : CharSequence {
    override val length: Int get() = 2
    override fun get(index: Int): Char = 'a' + index
}

class Word : Letters {
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = ""
}

fun box(): String {
    var walked = ""
    for (element in Plain()) walked += element
    val seen = "$walked ${Plain().toList()} ${Sub().toList()} ${Plain().map { it + 1 }}"
    if (seen != "7 [7] [7] [8]") return "iterable $seen"

    val counted = Countdown().asSequence().toList()
    if (counted != listOf("n3", "n2", "n1")) return "iterator $counted"

    val both = Both()
    val gathered = mutableListOf<String>().also { it.addAll(both) }
    val collection = "${both.toList()} ${listOf("c") + both} $gathered ${both.toSet()} ${both.size}"
    if (collection != "[d, e] [c, d, e] [d, e] [d, e] 2") return "collection $collection"

    val sack = Sack()
    val set = "${sack.toList()} ${HashSet<String>(sack)} ${sack.joinToString()} ${sack.size}"
    if (set != "[s] [s] s 1") return "set $set"

    var entries = ""
    for ((key, value) in Table()) entries += "$key$value"
    val map = "$entries ${Table().map { it.key }} ${Table().toList()} ${HashMap<String, String>(Table())}"
    if (map != "av [a] [(a, v)] {a=v}") return "map $map"

    val letters = Word().toList()
    return if (letters == listOf('a', 'b')) "OK" else "text $letters"
}
