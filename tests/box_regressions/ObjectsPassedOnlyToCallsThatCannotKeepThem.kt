// WITH_STDLIB
// An object a function builds into a local and only hands to functions that read or write its
// fields, or call its members, never to code that could keep it: the program's own functions and
// members, a call that gives the object back, an object that is kept by a global, a lambda or a
// return, and a loop that builds one per round while collections run.
class Counter(var count: Int, val label: String)

class Point(val x: Int, val y: Int) {
    fun sum() = x + y
    fun scaled(factor: Int) = x * factor + y * factor
}

var kept: Counter? = null

fun read(c: Counter): Int = c.count
fun bump(c: Counter) { c.count += 1 }
fun readThrough(c: Counter): Int = read(c) + 1
fun keep(c: Counter) { kept = c }
fun keepThrough(c: Counter) { keep(c) }
fun same(c: Counter): Counter = c
fun length(c: Counter): Int = c.label.length

fun onlyRead(): Int {
    val c = Counter(40, "read")
    return read(c) + readThrough(c)
}

fun written(): Int {
    val c = Counter(1, "written")
    bump(c)
    bump(c)
    return c.count
}

fun kept(): Int {
    val c = Counter(5, "kept")
    keep(c)
    c.count += 1
    return kept!!.count
}

fun keptThroughACall(): Int {
    val c = Counter(7, "through")
    keepThrough(c)
    c.count += 1
    return kept!!.count
}

fun handedBack(): Int {
    val c = Counter(9, "back")
    val d = same(c)
    d.count += 1
    return c.count
}

fun members(): Int {
    val p = Point(3, 4)
    return p.sum() + p.scaled(2)
}

fun inLambda(): Int {
    val c = Counter(2, "lambda")
    val f = { c.count + 1 }
    c.count += 5
    return f()
}

fun inLoop(rounds: Int): Long {
    var total = 0L
    for (i in 0 until rounds) {
        val c = Counter(i, "round" + i)
        bump(c)
        total += read(c) + length(c)
    }
    return total
}

// A collection runs while the object is alive and its fields hold the only references to the
// lists and strings: they must survive.
fun survivesCollections(): Int {
    val holder = Holder(listOf(1, 2, 3), "text".repeat(10))
    var garbage = 0
    for (i in 0 until 20000) {
        garbage += listOf(i, i + 1, i + 2).size
    }
    return total(holder) + garbage
}

class Holder(val numbers: List<Int>, val text: String)

fun total(h: Holder): Int = h.numbers.sum() + h.text.length

fun recursive(c: Counter, depth: Int): Int =
    if (depth == 0) read(c) else recursive(c, depth - 1) + 1

fun passedDown(): Int {
    val c = Counter(100, "down")
    return recursive(c, 5)
}

fun box(): String {
    if (onlyRead() != 81) return "FAIL onlyRead ${onlyRead()}"
    if (written() != 3) return "FAIL written"
    if (kept() != 6) return "FAIL kept"
    if (keptThroughACall() != 8) return "FAIL keptThroughACall"
    if (handedBack() != 10) return "FAIL handedBack"
    if (members() != 21) return "FAIL members ${members()}"
    if (inLambda() != 8) return "FAIL inLambda"
    if (inLoop(50000) != 1250513890L) return "FAIL inLoop ${inLoop(50000)}"
    if (survivesCollections() != 46 + 60000) return "FAIL survivesCollections"
    if (passedDown() != 105) return "FAIL passedDown"
    return "OK"
}
