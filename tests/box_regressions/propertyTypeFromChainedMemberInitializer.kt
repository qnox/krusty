
class Inner(val n: Int)
class Outer(val inner: Inner)

class Holder(val o: Outer) {
    val v = o.inner.n
    fun get(): Int = v
}

fun box(): String {
    val h = Holder(Outer(Inner(42)))
    return if (h.get() == 42) "OK" else "FAIL"
}
