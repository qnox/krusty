// WITH_STDLIB

// A loop over a class that implements `Iterator` iterates the class itself, reading each element
// through the class's own `next()` (kotlinc's `specializeIteratorIfPossible`).

class Walk(private val limit: Int) : Iterator<Int> {
    private var position = 0
    var nextCalls = 0
    override fun hasNext() = position < limit
    override fun next(): Int {
        nextCalls++
        return position++
    }
}

interface Cursor : Iterator<String>

class Letters(private val letters: List<String>) : Cursor {
    private var position = 0
    override fun hasNext() = position < letters.size
    override fun next(): String = letters[position++]
}

class Boxed<T>(private val items: List<T>) : Iterator<T> {
    private var position = 0
    override fun hasNext() = position < items.size
    override fun next(): T = items[position++]
}

open class Base : Iterator<String> {
    private var left = 2
    override fun hasNext() = left > 0
    override fun next(): String = "base${left--}"
}

class Derived : Base()

class Overloaded : Iterator<Int> {
    private var position = 0
    override fun hasNext() = position < 2
    override fun next(): Int = position++
    fun next(step: Int): Int = position + step
}

fun walk(w: Walk): Int {
    var sum = 0
    for (x in w) sum += x
    return sum
}

fun walkExplicit(w: Walk): Int {
    var sum = 0
    for (x in w.iterator()) sum += x
    return sum
}

fun cursor(c: Cursor): String {
    var out = ""
    for (x in c) out += x
    return out
}

fun boxed(b: Boxed<String>): Int {
    var length = 0
    for (x in b) length += x.length
    return length
}

fun derived(d: Derived): String {
    var out = ""
    for (x in d) out += x
    return out
}

fun overloaded(o: Overloaded): Int {
    var sum = 0
    for (x in o) sum += x
    return sum
}

fun mutable(m: MutableIterator<Int>): Int {
    var sum = 0
    for (x in m) sum += x
    return sum
}

fun listIterator(l: ListIterator<Int>): Int {
    var sum = 0
    for (x in l) sum += x
    return sum
}

fun <T : Base> generic(b: T): String {
    var out = ""
    for (x in b) out += x
    return out
}

open class Source {
    operator fun iterator(): Iterator<Int> = listOf(1, 2).iterator()
}

open class Sub : Source()

fun <T : Sub> typeParameterIterable(x: T): Int {
    var sum = 0
    for (v in x) sum += v
    return sum
}

fun box(): String {
    val w = Walk(4)
    if (walk(w) != 6) return "FAIL walk"
    if (w.nextCalls != 4) return "FAIL nextCalls ${w.nextCalls}"
    if (walkExplicit(Walk(4)) != 6) return "FAIL explicit"
    if (cursor(Letters(listOf("a", "b", "c"))) != "abc") return "FAIL cursor"
    if (boxed(Boxed(listOf("ab", "cde"))) != 5) return "FAIL boxed"
    if (derived(Derived()) != "base2base1") return "FAIL derived"
    if (overloaded(Overloaded()) != 1) return "FAIL overloaded"
    if (mutable(mutableListOf(1, 2, 3).iterator()) != 6) return "FAIL mutable"
    if (listIterator(listOf(1, 2, 3).listIterator()) != 6) return "FAIL listIterator"
    if (generic(Derived()) != "base2base1") return "FAIL generic"
    if (typeParameterIterable(Sub()) != 3) return "FAIL typeParameterIterable"
    return "OK"
}
