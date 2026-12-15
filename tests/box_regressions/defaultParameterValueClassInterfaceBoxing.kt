interface IFoo {
    fun foo(): String
}

interface IGen<T> {
    fun get(): T
}

class Plain : IFoo {
    override fun foo() = "plain"
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Z(val z: Int) : IFoo {
    override fun foo() = z.toString()
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val s: String) : IFoo {
    override fun foo() = s
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val v: Any?) : IFoo {
    override fun foo() = v.toString()
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class WG(val x: Int) : IGen<Int> {
    override fun get() = x
}

fun getZ(): Z = Z(5)

fun getZNull(): Z? = Z(6)

fun testZ(z: IFoo = Z(42)) = z.foo()

fun testS(s: IFoo = S("ok")) = s.foo()

fun testN(n: IFoo = N(null)) = n.foo()

fun testNullableParam(z: Z? = Z(42)) = z!!.z

fun testAnyParam(z: Any = Z(42)) = (z as Z).z

fun testNullableInterface(z: IFoo? = Z(42)) = z?.foo() ?: "none"

fun testGenDefault(g: IGen<Int> = WG(11)) = g.get()

fun testGetZDefault(z: IFoo = getZ()) = z.foo()

fun testGetZNullDefault(z: IFoo? = getZNull()) = z?.foo() ?: "none"

fun testAlreadyBoxed(z: Z?, x: IFoo = z!!) = x.foo()

fun testPlain(p: IFoo = Plain()) = p.foo()

fun retINull(): IFoo? = Z(3)

fun takeINull(x: IFoo?) = x?.foo() ?: "none"

fun <T> takeGenT(x: IGen<T>) = x.get()

fun <T> takeGenTNull(x: IGen<T>?) = x?.get()

fun box(): String {
    if (testZ() != "42") return "fail z"
    if (testZ(Z(7)) != "7") return "fail z arg"
    if (testS() != "ok") return "fail s"
    if (testS(S("hi")) != "hi") return "fail s arg"
    if (testN() != "null") return "fail n"
    if (testN(N("n")) != "n") return "fail n arg"
    if (testNullableParam() != 42) return "fail nullable param"
    if (testNullableParam(Z(8)) != 8) return "fail nullable param arg"
    if (testAnyParam() != 42) return "fail any param"
    if (testAnyParam(Z(9)) != 9) return "fail any param arg"
    if (testNullableInterface() != "42") return "fail nullable iface"
    if (testNullableInterface(Z(10)) != "10") return "fail nullable iface arg"
    if (testNullableInterface(null) != "none") return "fail nullable iface null"
    if (testGenDefault() != 11) return "fail gen"
    if (testGenDefault(WG(12)) != 12) return "fail gen arg"
    if (testGetZDefault() != "5") return "fail getZ"
    if (testGetZDefault(Z(13)) != "13") return "fail getZ arg"
    if (testGetZNullDefault() != "6") return "fail getZNull"
    if (testGetZNullDefault(Z(14)) != "14") return "fail getZNull arg"
    if (testGetZNullDefault(null) != "none") return "fail getZNull null"
    if (testAlreadyBoxed(Z(9)) != "9") return "fail boxed"
    if (testAlreadyBoxed(null, Z(10)) != "10") return "fail boxed arg"
    if (testPlain() != "plain") return "fail plain"
    if (testPlain(Plain()) != "plain") return "fail plain arg"
    if (retINull()?.foo() != "3") return "fail retINull"
    if (takeINull(Z(17)) != "17") return "fail takeINull"
    if (takeINull(null) != "none") return "fail takeINull null"
    if (takeGenT(WG(18)) != 18) return "fail takeGenT"
    if (takeGenTNull(WG(19)) != 19) return "fail takeGenTNull"
    if (takeGenTNull<Int>(null) != null) return "fail takeGenTNull null"
    val localNullable: IFoo? = Z(4)
    if (localNullable?.foo() != "4") return "fail localNullable"
    return "OK"
}
