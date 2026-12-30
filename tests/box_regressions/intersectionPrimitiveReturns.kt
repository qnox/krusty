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

// An unboxed result a caller takes at `Int?`, converts, or reads through a reference.
interface N1 {
    fun n(): Any
}

interface N2 {
    fun n(): Int
}

interface N12 : N1, N2

fun nullableReceiver(n: N12?): Int? = n?.n()

fun nullableResult(n: N12): Int? = if (n.n() > 2) n.n() else null

fun converted(n: N12): Long = n.n().toLong() + n.n()

fun letResult(n: N12): Int = n.n().let { it + 1 }

fun viaReference(n: N12): Int {
    val reference = n::n
    return reference()
}

private class PrimImpl : IIntAny1, IIntAny2, N12 {
    override fun foo(): Int = 42

    override fun n(): Int = 3
}

fun box(): String {
    val impl = PrimImpl()
    discard1(impl)
    discard2(impl)
    if (test1(impl) + test2(impl) != 84) return "FAIL"
    if (nullableReceiver(impl) != 3) return "nullable receiver"
    if (nullableReceiver(null) != null) return "null receiver"
    if (nullableResult(impl) != 3) return "nullable result"
    if (converted(impl) != 6L) return "converted"
    if (letResult(impl) != 4) return "let"
    if (viaReference(impl) != 3) return "reference"
    return "OK"
}
