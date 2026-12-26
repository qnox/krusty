// WITH_STDLIB
// A call needs no check for a pending exception when its callee cannot leave one. The callees that
// can (a function that throws, one that calls a function that throws, one a `try` does not catch)
// still reach their handler, and a function that only reads a field or compares numbers does not
// change what the caller sees.
class Counter(var count: Int) {
    val twice: Int get() = count * 2
    fun bump(): Int = ++count
    fun failAt(limit: Int): Int {
        if (count >= limit) throw IllegalStateException("limit")
        return count
    }
}

fun readsOnly(counter: Counter): Int = counter.twice + counter.count

fun throwsThrough(counter: Counter): Int = counter.failAt(1) + 1

fun catchesInside(counter: Counter): Int =
    try {
        counter.failAt(0)
    } catch (e: IllegalStateException) {
        -1
    }

fun catchesNothing(counter: Counter): Int =
    try {
        counter.failAt(0)
    } catch (e: IndexOutOfBoundsException) {
        -2
    }

fun compares(a: Long, b: Long): Int = a.compareTo(b)

fun divides(a: Int, b: Int): Int = a / b

fun box(): String {
    val counter = Counter(3)
    if (readsOnly(counter) != 9) return "fail reads: ${readsOnly(counter)}"
    if (compares(1L, 2L) != -1 || compares(2L, 2L) != 0) return "fail compares"
    if (divides(7, 2) != 3) return "fail divides"
    try {
        divides(1, 0)
        return "fail divide by zero"
    } catch (e: ArithmeticException) {
    }
    try {
        throwsThrough(counter)
        return "fail throwsThrough"
    } catch (e: IllegalStateException) {
        if (e.message != "limit") return "fail message: ${e.message}"
    }
    if (catchesInside(counter) != -1) return "fail catchesInside"
    try {
        catchesNothing(counter)
        return "fail catchesNothing"
    } catch (e: IllegalStateException) {
    }
    val list = ArrayList<Int>()
    repeat(1000) { list.add(it) }
    var sum = 0L
    for (x in list) sum += x
    if (sum != 499500L) return "fail sum: $sum"
    return "OK"
}
