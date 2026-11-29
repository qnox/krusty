// WITH_STDLIB

// An extension declared on `Collection<T>` reads its `T` from the receiver's applied supertype. A
// receiver whose argument is the caller's own type parameter binds `T` to it: the result keeps that
// type parameter, it is not widened to `Any`.
fun <T> copyOf(list: List<T>) = list.toMutableList()

fun <T> appended(element: T) = listOf(element).toMutableList().also { it.add(element) }

fun box(): String {
    val copy: MutableList<String> = copyOf(listOf("a"))
    copy.add("b")
    if (copy.size != 2) return "Fail: copy ${copy.size}"
    val appended: MutableList<String> = appended("x")
    if (appended != listOf("x", "x")) return "Fail: appended $appended"
    return "OK"
}
