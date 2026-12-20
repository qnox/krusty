fun takeCs(c: CharSequence) = c.length
fun takeComparable(c: Comparable<String>) = c.compareTo("b")
fun <T> length(a: T & Any): Int where T : Comparable<T>?, T : CharSequence? = takeCs(a)
fun <T : Comparable<String>?> compared(a: T & Any): Int where T : CharSequence? = takeComparable(a)

fun box(): String {
    val n = length<String>("abc")
    if (n != 3) return "length $n"
    val c = compared<String?>("b")
    if (c != 0) return "compared $c"
    return "OK"
}
