package propertyupdates

var hits: Int = 0

object Board {
    var score: Int = 0
}

class Tally {
    var total: Int = 0
    fun add(amount: Int) {
        total += amount
        total++
        ++total
        this.total -= amount
        this.total--
    }
}

fun through(tally: Tally, other: Tally) {
    tally.total += 1
    tally.total++
    val old = tally.total--
    val now = ++tally.total
    var current = other
    current.total += 2
    current.total++
}

fun global() {
    hits += 1
    hits++
    Board.score += 2
    Board.score++
}
