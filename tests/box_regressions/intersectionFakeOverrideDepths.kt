interface IA {
    fun foo(): Any
}

interface IB {
    fun foo(): CharSequence
}

interface IC1 : IA, IB

interface IC2 : IB, IA

interface ID1 : IA, IC2

interface ID2 : IC2, IA

interface IWrapA : IA

interface IWrapB : IB

interface IE1 : IA, IWrapB

interface IE2 : IWrapB, IA

interface IF1 : IWrapA, IB

interface IF2 : IB, IWrapA

class Impl : IC1, IC2, ID1, ID2, IE1, IE2, IF1, IF2 {
    override fun foo(): String = "ok"
}

fun callIC1(x: IC1): CharSequence = x.foo()

fun callIC2(x: IC2): CharSequence = x.foo()

fun callID1(x: ID1): CharSequence = x.foo()

fun callID2(x: ID2): CharSequence = x.foo()

fun callIE1(x: IE1): CharSequence = x.foo()

fun callIE2(x: IE2): CharSequence = x.foo()

fun callIF1(x: IF1): CharSequence = x.foo()

fun callIF2(x: IF2): CharSequence = x.foo()

fun box(): String {
    val impl = Impl()
    val all = listOf(
        callIC1(impl),
        callIC2(impl),
        callID1(impl),
        callID2(impl),
        callIE1(impl),
        callIE2(impl),
        callIF1(impl),
        callIF2(impl),
    )
    return if (all.all { it == "ok" }) "OK" else "FAIL:$all"
}
