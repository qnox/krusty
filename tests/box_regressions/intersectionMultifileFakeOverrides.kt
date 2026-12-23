// FILE: Defs.kt
interface IA {
    fun foo(): Any
}

interface IB {
    fun foo(): CharSequence
}

interface IC1 : IA, IB

interface IC2 : IB, IA

interface IWrapB : IB

interface IE2 : IWrapB, IA

class Impl : IC1, IC2, IE2 {
    override fun foo(): String = "ok"
}

// FILE: Callers.kt
fun callIC1(x: IC1): CharSequence = x.foo()

fun callIC2(x: IC2): CharSequence = x.foo()

fun callIE2(x: IE2): CharSequence = x.foo()

fun box(): String {
    val impl = Impl()
    return if (
        callIC1(impl) == "ok" &&
        callIC2(impl) == "ok" &&
        callIE2(impl) == "ok"
    ) "OK" else "FAIL"
}
