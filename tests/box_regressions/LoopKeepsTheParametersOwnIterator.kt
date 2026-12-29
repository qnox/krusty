// A loop over a parameter keeps the parameter's own iterator, whatever a lambda beside it makes.
class Counting(private var left: Int) : Iterator<Int> {
    var taken = 0
    override fun hasNext(): Boolean = left > 0
    override fun next(): Int {
        taken++
        return left--
    }
}

class Once : Iterator<Int> {
    private var left = 1
    override fun hasNext(): Boolean = left > 0
    override fun next(): Int {
        left--
        return 100
    }
}

fun drain(source: Iterator<Int>): Int {
    val make = {
        val own = Counting(3)
        var made = 0
        while (own.hasNext()) made += own.next()
        made
    }
    var sum = make()
    while (source.hasNext()) sum += source.next()
    return sum
}

fun box(): String {
    val got = drain(Once())
    return if (got == 106) "OK" else "drained $got"
}
