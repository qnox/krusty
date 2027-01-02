interface IA {
    fun foo(): Any
}

interface IB {
    fun foo(): CharSequence
}

class Impl : IA, IB {
    override fun foo(): String = "ok"
}

fun <T> generic1(x: T): CharSequence where T : IA, T : IB = x.foo()

fun <T> generic2(x: T): CharSequence where T : IB, T : IA = x.foo()

fun box(): String {
    val impl = Impl()
    return if (generic1(impl).toString() + generic2(impl).toString() == "okok") "OK" else "FAIL"
}
