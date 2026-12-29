// A captured `var` whose cell no closure keeps, and one a closure does keep, in loops and across
// calls: the cell must be fresh per declaration and shared with every closure that took it.
inline fun <T> Iterable<T>.each(block: (T) -> Unit) { for (x in this) block(x) }

var kept: (() -> Int)? = null

fun inlineOnly(xs: List<Int>): Int { var sum = 0; xs.each { sum += it }; return sum }

fun freshPerRound(rounds: Int): Int {
    var total = 0
    for (round in 0 until rounds) {
        var acc = round
        listOf(1, 2, 3).each { acc += it }
        total += acc
    }
    return total
}

fun keeping(): Int {
    var n = 10
    kept = { n += 1; n }
    listOf(1).each { n += 100 }
    return n
}

fun twoCells(): String {
    var a = "x"
    var b = "y"
    listOf(1, 2).each { a += it; b = a + b }
    return a + b
}

fun box(): String {
    if (inlineOnly(listOf(1, 2, 3)) != 6) return "inlineOnly"
    if (freshPerRound(3) != 0 + 6 + 1 + 6 + 2 + 6) return "freshPerRound"
    if (keeping() != 110) return "keeping"
    if (kept!!() != 111 || kept!!() != 112) return "kept shares the cell"
    if (twoCells() != "x12x12x1y") return "twoCells"
    return "OK"
}
