// Increments, decrements and augmented assignments of properties, through every kind of receiver.

var hits: Int = 0

object Board {
    var score: Int = 0
}

class Tally {
    var total: Int = 0

    fun add(amount: Int): Int {
        total += amount
        total++
        ++total
        this.total -= 1
        return this.total--
    }
}

fun probe(tally: Tally): String {
    var rewritten = 1
    val old = tally.add(5)
    tally.total += 1
    val before = tally.total++
    val after = ++tally.total
    var current = tally
    current.total += 2
    current.total++
    hits += 2
    hits++
    Board.score += 3
    Board.score--
    return "$old|$before|$after|${tally.total}|$hits|${Board.score}|$rewritten"
}

fun box(): String {
    val result = probe(Tally())
    return if (result == "6|6|8|11|3|2|1") "OK" else result
}
