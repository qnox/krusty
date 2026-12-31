// A loop over an iterable whose iterator the function itself makes runs the class's own members, in
// order, and an iterator that leaves the function or is subclassed still behaves as it did. A member
// called directly on its class keeps what the call did: the file initializers its body reaches run.
// FILE: Initialized.kt
class Initializing {
    fun value(): Int = initializedValue()
}

fun initializedValue(): Int = 7

val initializer = run { initialized += "i"; 1 }

// FILE: main.kt
var initialized = ""
val log = StringBuilder()
var saved: Iterator<Int>? = null

class Counter(private val n: Int) : Iterator<Int> {
    private var i = 0
    override fun hasNext(): Boolean { log.append('h'); return i < n }
    override fun next(): Int { log.append('n'); return i++ }
}

class Counting(private val n: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = Counter(n)
}

open class Base(protected val n: Int) : Iterator<Int> {
    protected var i = 0
    override fun hasNext(): Boolean = i < n
    override fun next(): Int = i++
}

class Doubling(n: Int) : Base(n) {
    override fun next(): Int = super.next() * 2
}

class Doubled(private val n: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = Doubling(n)
}

class Keeping(private val n: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = Counter(n).also { saved = it }
}

class Literal(private val n: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = object : Iterator<Int> {
        private var i = 0
        override fun hasNext(): Boolean = i < n
        override fun next(): Int = i++
    }
}

fun sumLiteral(l: Literal): Int { var s = 0; for (x in l) s += x; return s }

fun capturing(limit: Int): Int {
    var calls = 0
    val it = object : Iterator<Int> {
        var i = 0
        override fun hasNext(): Boolean { calls++; return i < limit }
        override fun next(): Int = i++
    }
    var s = 0
    while (it.hasNext()) s += it.next()
    return s * 100 + calls
}

fun sum(c: Counting): Int { var s = 0; for (x in c) s += x; return s }
fun sumDoubled(d: Doubled): Int { var s = 0; for (x in d) s += x; return s }
fun sumKept(k: Keeping): Int { var s = 0; for (x in k) s += x; return s }
fun peek(c: Counting): String {
    val it = c.iterator()
    return "${it.hasNext()}${it.hasNext()}${it.next()}${it.next()}${it.hasNext()}"
}

fun box(): String {
    if (initialized != "") return "initialized early " + initialized
    if (Initializing().value() != 7) return "initialized value"
    if (initialized != "i") return "initializer " + initialized
    if (sum(Counting(4)) != 6) return "sum"
    if (log.toString() != "hnhnhnhnh") return "order " + log
    if (sumDoubled(Doubled(4)) != 12) return "override"
    if (sumKept(Keeping(3)) != 3) return "kept"
    val kept = saved ?: return "saved"
    if (kept.hasNext()) return "kept iterator was not run to its end"
    log.setLength(0)
    if (peek(Counting(2)) != "truetrue01false") return "peek " + peek(Counting(2))
    if (log.toString() != "hhnnh") return "peek order " + log
    if (sumLiteral(Literal(5)) != 10) return "literal"
    if (capturing(4) != 605) return "capturing " + capturing(4)
    return "OK"
}

