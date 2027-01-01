class Boom(val n: Int) : Exception("boom " + n)

var total = 0

fun deep(n: Int): Int {
    if (n == 0) throw Boom(7)
    return deep(n - 1) + 1
}

fun guarded(n: Int): String =
    try {
        deep(n).toString()
    } catch (e: Boom) {
        "caught " + e.n
    } finally {
        total += 1
    }

fun box(): String {
    val log = StringBuilder()
    log.append(guarded(3)).append('\n')
    log.append(guarded(50)).append('\n')
    var sum = 0
    for (i in 0 until 2000) {
        try {
            if (i % 3 == 0) throw Boom(i)
            sum += i
        } catch (e: Boom) {
            sum -= e.n
        }
    }
    log.append(sum).append('\n')
    log.append(total).append('\n')
    try {
        val list = listOf(1, 2, 3)
        log.append(list[5])
    } catch (e: IndexOutOfBoundsException) {
        log.append("index\n")
    }
    try {
        log.append(1 / (total - total))
    } catch (e: ArithmeticException) {
        log.append("arithmetic\n")
    }
    val expected = "caught 7\ncaught 7\n666334\n2\nindex\narithmetic\n"
    return if (log.toString() == expected) "OK" else log.toString()
}
