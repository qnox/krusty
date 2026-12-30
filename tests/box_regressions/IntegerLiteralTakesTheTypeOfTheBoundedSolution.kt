fun <T : Comparable<T>> two(x: T, y: T): Int = x.compareTo(y)
fun <T> both(x: T, y: T): Int where T : Comparable<T>, T : Number = x.compareTo(y)
fun <T : Comparable<T>> nul(x: T?, y: T?): Any? = y

open class Q : Comparable<Q> { override fun compareTo(other: Q): Int = 0 }
class R : Q()

fun relation(b: Byte): Int {
    var total = 0
    total += two(1, 2L) + two(2L, 1) + two(b, 1) + two(1, b) + two(1u, 2uL)
    total += both(1, 2L)
    nul(1, 2L)
    total += two(R(), Q())
    return total
}

fun box(): String = if (relation(1) == -2) "OK" else "wrong ${relation(1)}"
