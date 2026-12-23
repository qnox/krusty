open class DefaultBase {
    open fun f(x: Int = 1) = x
    fun g(x: Int = 2) = x
}

class DefaultSub : DefaultBase() {
    fun callSelf() = f() + g()
}

object DefaultObj : DefaultBase()

interface DefaultIface {
    fun fi(x: Int = 3) = x
}

interface DefaultSubIface : DefaultIface {
    fun bar() = fi()
}

class DefaultImpl : DefaultSubIface {
    fun baz() = fi()
}

enum class DefaultEnum : DefaultIface {
    A;
    fun callFromEnum() = fi()
}

fun box(): String {
    val total = DefaultSub().callSelf() +
        DefaultSub().f() +
        DefaultSub().g() +
        DefaultObj.f() +
        DefaultObj.g() +
        DefaultImpl().bar() +
        DefaultImpl().baz() +
        DefaultImpl().fi() +
        DefaultEnum.A.callFromEnum() +
        DefaultEnum.A.fi()
    return if (total == 24) "OK" else "fail: $total"
}
