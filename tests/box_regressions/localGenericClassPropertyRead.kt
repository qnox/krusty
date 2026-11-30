// A read of a property declared in a local generic class's body has the declared type applied to
// the receiver's type arguments, as a member function's result does.

fun box(): String {
    class B<T>(item: T) {
        var p: T = item
        val q: List<T> get() = listOf(p)
    }
    val b = B("b")
    val declared: String = b.p
    val element: String = b.q[0]
    val result = declared + b.p + element + "" + b.p
    return if (result == "bbbb") "OK" else result
}
