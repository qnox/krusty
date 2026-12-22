interface A {
    fun foo(): Any
}

interface B {
    fun foo(): CharSequence
}

interface C : A {
    override fun foo(): Any
}

open class D {
    open fun foo(): String = "O"
}

open class E : D()

class F : E(), A, B, C

interface GB {
    fun g(): CharSequence
}

open class GD<T>(private val value: T) {
    open fun g(): T = value
}

open class GE : GD<String>("K")

class GF : GE(), GB

interface IDef {
    fun withDefault(x: Int = 1): Any
}

open class DefBase {
    open fun withDefault(x: Int): String = "D$x"
}

open class DefMid : DefBase()

class DefF : DefMid(), IDef

fun box(): String {
    val f = F()
    val fs: String = f.foo()
    val a: A = f
    val b: B = f
    val c: C = f
    val d: D = f
    val e: E = f
    if (a.foo() != "O" || b.foo() != "O" || c.foo() != "O" || d.foo() != "O" || e.foo() != "O") {
        return "FAIL_F"
    }

    val gf = GF()
    val gs: String = gf.g()
    val gb: GB = gf
    val gd: GD<String> = gf
    val ge: GE = gf
    if (gb.g() != "K" || gd.g() != "K" || ge.g() != "K") {
        return "FAIL_G"
    }

    val df = DefF()
    val dDefault: String = df.withDefault()
    val dExplicit: String = df.withDefault(2)
    val di: IDef = df
    if (dDefault != "D1" || dExplicit != "D2" || di.withDefault() != "D1") {
        return "FAIL_DEF"
    }

    return fs + gs
}
