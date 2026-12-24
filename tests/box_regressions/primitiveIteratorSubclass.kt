// `IntIterator.next()` is final: it boxes the result of the abstract `nextInt()`. It must reach
// both a source subclass and the iterators the library makes.
class Countdown(private var left: Int) : IntIterator() {
    override fun hasNext() = left > 0
    override fun nextInt() = left--
}

fun drain(it: Iterator<Int>): Int {
    var sum = 0
    while (it.hasNext()) sum += it.next()
    return sum
}

fun box(): String {
    val own: IntIterator = Countdown(3)
    if (own.next() != 3) return "Fail subclass next"
    if (drain(own) != 3) return "Fail subclass drain"
    val array = intArrayOf(4, 5, 6).iterator()
    if (array.next() != 4) return "Fail array next"
    if (array.nextInt() != 5) return "Fail array nextInt"
    if (drain(array) != 6) return "Fail array drain"
    val range = (1..4).iterator()
    if (range.next() != 1) return "Fail range next"
    if (drain(range) != 9) return "Fail range drain"
    return "OK"
}
