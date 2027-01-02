// MODULE: lib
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

interface IAny {
    fun num(): Any
}

interface IInt {
    fun num(): Int
}

interface IIntAny1 : IAny, IInt

interface IIntAny2 : IInt, IAny

class Impl : IC1, IC2, IE2, IIntAny1, IIntAny2 {
    override fun foo(): String = "ok"

    override fun num(): Int = 7
}

// MODULE: main(lib)
// FILE: CrossModuleIntersectionCaller.kt
fun callIC1(x: IC1): CharSequence = x.foo()

fun callIC2(x: IC2): CharSequence = x.foo()

fun callIE2(x: IE2): CharSequence = x.foo()

fun callInt1(x: IIntAny1): Int = x.num()

fun callInt2(x: IIntAny2): Int = x.num()

fun box(): String {
    val impl = Impl()
    return if (
        callIC1(impl) == "ok" &&
        callIC2(impl) == "ok" &&
        callIE2(impl) == "ok" &&
        callInt1(impl) + callInt2(impl) == 14
    ) "OK" else "FAIL"
}
