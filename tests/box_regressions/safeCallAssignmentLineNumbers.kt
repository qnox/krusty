class A(val b: B?)
class B {
    var p: Int = 0
    inline var ip: Int
        get() = p
        set(value) { p = value }
    fun never(): Nothing = throw RuntimeException()
}

fun makeA(): A? = A(B())
fun makeB(): B? = B()
fun runBlock(f: () -> Unit) = f()

fun testAssignments(a: A?, b: B?): Int {
    var calls = 0
    b?.p = 1
    calls += b?.p ?: 0
    a?.b?.p = 4
    makeB()?.p = 6
    calls += a?.b?.p ?: 0
    runBlock {
        makeB()?.p = 1
    }
    runBlock {
        makeB()?.ip = 2
    }
    return calls
}

fun testNever(b: B?) {
    b?.never()
    makeB()
}

fun testThrowRhs(b: B?) {
    b?.p = throw RuntimeException()
    makeB()
}

fun box(): String {
    val b = B()
    val a = makeA()
    val calls = testAssignments(a, b)
    testAssignments(null, null)
    testNever(null)
    testThrowRhs(null)
    return if (calls == 5) "OK" else "Fail: $calls"
}
