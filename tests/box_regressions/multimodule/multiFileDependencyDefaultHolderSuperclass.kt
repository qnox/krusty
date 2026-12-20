// WITH_STDLIB
// MODULE: lib
// JVM_DEFAULT_MODE: disable
// FILE: lib.kt
interface DirectI {
    fun direct(): String = "Direct"
    val directTag: String get() = "DirectTag"
}

interface BaseI<T> {
    fun value(x: T): T = x
    val tag: String get() = "BaseI"
}

interface SubI<T> : BaseI<T>

interface CovDep {
    fun produce(): Any
}

// MODULE: main(lib)
// FILE: base.kt
open class Base : SubI<String>, DirectI

OPTIONAL_JVM_INLINE_ANNOTATION
value class Boxed(val v: Int) : SubI<Int>, DirectI

interface BaseCov : CovDep {
    override fun produce(): String = "Cov"
}

// FILE: sub.kt
class Sub : Base()

interface SubCov : BaseCov

class CovImpl : SubCov

fun box(): String {
    val s: BaseI<String> = Sub()
    val d: DirectI = Sub()
    val b = Boxed(7)
    val bi: BaseI<Int> = b
    val cov: CovDep = CovImpl()
    if (s.value("OK") != "OK") return "fail-sub-fn"
    if (s.tag != "BaseI") return "fail-sub-prop"
    if (d.direct() != "Direct" || d.directTag != "DirectTag") return "fail-direct"
    if (b.value(42) != 42) return "fail-vc-fn"
    if (b.tag != "BaseI") return "fail-vc-prop"
    if (b.direct() != "Direct") return "fail-vc-direct"
    if (bi.value(9) != 9) return "fail-vc-iface"
    if (cov.produce() != "Cov") return "fail-cov"
    return "OK"
}
