// MODULE: lib
package lib

class Words(private var left: Int) : Iterator<String> {
    override fun hasNext() = left > 0
    override fun next(): String = "w" + left--
}

fun firstMatch(ascending: Boolean, limit: Int, wanted: Int): Int {
    val indices = if (ascending) 0..limit else limit downTo 0
    val walk: IntIterator = indices.iterator()
    while (walk.hasNext()) {
        val index = walk.next()
        if (index == wanted) return index
    }
    return -1
}

fun total(walk: IntIterator): Int {
    var sum = 0
    while (walk.hasNext()) sum += walk.next()
    return sum
}

fun anonymousCountdown(from: Int): IntIterator = object : IntIterator() {
    private var left = from
    override fun hasNext() = left > 0
    override fun nextInt() = left--
}

// MODULE: main(lib)
import lib.*

class Pair2(private var left: Int) : IntIterator() {
    override fun hasNext() = left > 0
    override fun nextInt() = left--
}

fun box(): String {
    val words = Words(2)
    var text = ""
    while (words.hasNext()) text += words.next()
    if (text != "w2w1") return "words $text"
    if (firstMatch(true, 5, 3) != 3) return "ascending"
    if (firstMatch(false, 5, 2) != 2) return "descending"
    if (firstMatch(true, 2, 9) != -1) return "missing"
    // The runtime's own primitive iterators, reached through the library's `IntIterator` code.
    if (total(intArrayOf(4, 5).iterator()) != 9) return "array"
    if (total((1..4).iterator()) != 10) return "range"
    // The final `next()` of an iterator class made by another module, an anonymous one, a local
    // one and one of this module, each reached through the library's `IntIterator` code.
    if (total(anonymousCountdown(3)) != 6) return "library anonymous"
    if (total(object : IntIterator() {
            private var left = 4
            override fun hasNext() = left > 0
            override fun nextInt() = left--
        }) != 10) return "anonymous"
    class Local(private var left: Int) : IntIterator() {
        override fun hasNext() = left > 0
        override fun nextInt() = left--
    }
    if (total(Local(2)) != 3) return "local"
    if (total(Pair2(5)) != 15) return "module class"
    return "OK"
}
