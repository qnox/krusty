// FILE: base.kt
interface IA {
    fun foo(): Any
    val ro: Any
}

interface IG<T> {
    var prop: T
}

open class B {
    open fun foo(): CharSequence = "OK"
    open val ro: CharSequence = "RO"
    open var prop: String = "P"
}

open class C : B(), IA, IG<String>

interface IDel {
    fun del(): Any
}

open class DelImpl : IDel {
    override fun del(): CharSequence = "Del"
}

open class CDel(d: DelImpl) : IDel by d

// FILE: sub.kt
interface ID {
    fun foo(): Any
    val ro: Any
}

interface IG2<T> {
    var prop: T
}

class D : C()

class D2 : C(), ID, IG2<String>

open class SubSame : C() {
    override fun foo(): CharSequence = "Same"
    override val ro: CharSequence = "ROSame"
    override var prop: String = "PSame"
}

class DSubSame : SubSame()

class DDel(d: DelImpl) : CDel(d)

fun box(): String {
    val d: IA = D()
    val dg: IG<String> = D()
    val d2: ID = D2()
    val dg2: IG2<String> = D2()
    val ss: IA = DSubSame()
    val ssg: IG<String> = DSubSame()
    val del: IDel = DDel(DelImpl())
    dg.prop = "Q"
    return if (d.foo() == "OK" && d.ro == "RO" && dg.prop == "Q" && d2.foo() == "OK" && dg2.prop == "P" && ss.foo() == "Same" && ssg.prop == "PSame" && del.del() == "Del") "OK" else "FAIL"
}
