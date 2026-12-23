interface IAny {
    fun foo(): Any
}

interface IInt {
    fun foo(): Int
}

interface IIntAny1 : IAny, IInt

interface IIntAny2 : IInt, IAny

fun test1(x: IIntAny1): Int = x.foo()

fun test2(x: IIntAny2): Int = x.foo()

fun discard1(x: IIntAny1) {
    x.foo()
}

fun discard2(x: IIntAny2) {
    x.foo()
}

private class PrimImpl : IIntAny1, IIntAny2 {
    override fun foo(): Int = 42
}

fun box(): String {
    val impl = PrimImpl()
    discard1(impl)
    discard2(impl)
    return if (test1(impl) + test2(impl) == 84) "OK" else "FAIL"
}
