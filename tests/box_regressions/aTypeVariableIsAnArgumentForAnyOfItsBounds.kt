fun takeCs(c: CharSequence) = c.length
fun takeU(u: UInt) = u.toInt()
fun <T> second(a: T) where T : Comparable<T>, T : CharSequence = takeCs(a)
fun <T : X, X> chained(a: T) where X : Comparable<X>, X : CharSequence = takeCs(a)
fun <T : X, X : Comparable<UInt>> unsigned(a: T) where X : UInt = takeU(a)
fun <T : X, X : Comparable<UInt>> contained(a: T): Boolean where X : UInt = (1U..10U).contains(a)
fun <T : X, X : Comparable<Int>> member(a: T): Boolean where X : Int = a in 1..10

fun box(): String {
    val results = listOf(second("ab"), chained("abc"), unsigned(4U))
    if (results != listOf(2, 3, 4)) return "$results"
    if (!contained(3U) || contained(11U)) return "contains"
    if (!member(3) || member(0)) return "in"
    return "OK"
}
