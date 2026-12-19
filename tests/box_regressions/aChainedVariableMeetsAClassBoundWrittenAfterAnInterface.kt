fun takeI(i: Int) = i + 1
fun <T : X, X : Comparable<Int>> next(a: T) where X : Int = takeI(a)
fun <T : X, X> nextWhere(a: T) where X : Comparable<Int>, X : Int = takeI(a)

fun box(): String {
    val results = listOf(next(1), nextWhere(2))
    return if (results == listOf(2, 3)) "OK" else "$results"
}
