interface IA {
    fun foo(): Any
    val ro: Any
}

interface ID {
    fun foo(): Any
    val ro: Any
}

open class B {
    open fun foo(): CharSequence = "OK"
    open val ro: CharSequence = "ro"
}

open class C : B(), IA

class D : C()

class D2 : C(), ID

open class SubSame : C() {
    override fun foo(): CharSequence = "SubSame"
    override val ro: CharSequence = "SubSameRo"
}

class DSubSame : SubSame()

interface PAny {
    fun partial(): Any
}

interface PCs {
    fun partial(): CharSequence
}

open class PBase {
    open fun partial(): String = "P"
}

open class PMid : PBase(), PAny

class PSub : PMid(), PCs

interface IG<T> {
    fun bar(x: T): T
}

open class BG {
    open fun bar(x: String): String = x
}

open class CG : BG(), IG<String>

class DG : CG()

interface IP<T> {
    var gp: T
}

open class BP {
    open var gp: String = "gp"
}

open class CP : BP(), IP<String>

class DP : CP()

interface BoxedAny {
    fun num(): Any
}

interface BoxedInt {
    fun num(): Int
}

open class NumBase {
    open fun num(): Any = 1
}

open class NumMid : NumBase() {
    override fun num(): Int = 42
}

open class NumSub : NumMid(), BoxedInt, BoxedAny

interface IAbs {
    fun absFoo(): Any
}

open class AbsBase {
    open fun absFoo(): CharSequence = "Abs"
}

abstract class AbsMid : AbsBase(), IAbs

class AbsSub : AbsMid()

fun box(): String {
    val d = D()
    val a: IA = d
    val d2 = D2()
    val id: ID = d2
    if (a.foo() != "OK" || d.foo() != "OK") return "fail: foo"
    if (a.ro != "ro" || d.ro != "ro") return "fail: ro"
    if (id.foo() != "OK" || id.ro != "ro") return "fail: D2"

    val subSame: IA = DSubSame()
    if (subSame.foo() != "SubSame" || subSame.ro != "SubSameRo") return "fail: SubSame"

    val p: PCs = PSub()
    val pAny: PAny = PSub()
    if (p.partial() != "P" || pAny.partial() != "P") return "fail: partial"

    val dg: IG<String> = DG()
    if (dg.bar("bar") != "bar") return "fail: generic fn"

    val dp: IP<String> = DP()
    dp.gp = "gp2"
    if (dp.gp != "gp2") return "fail: generic prop"

    val ns = NumSub()
    val ba: BoxedAny = ns
    val bi: BoxedInt = ns
    if (ns.num() != 42 || ba.num() != 42 || bi.num() != 42) return "fail: boxed"

    val abs: IAbs = AbsSub()
    if (abs.absFoo() != "Abs") return "fail: abs"

    return "OK"
}
